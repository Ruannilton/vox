use std::any::Any;
use std::cmp::Ordering as CmpOrdering;
use std::collections::{BinaryHeap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

const DEFAULT_RESERVED_CORES: usize = 2;
const DEFAULT_MIN_WORKER_COUNT: usize = 2;
const DEFAULT_MAX_WORKER_COUNT: usize = 8;

type BoxedJob = Box<dyn FnOnce() + Send + 'static>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum JobPriority {
    Interactive = 0,
    Simulation = 1,
    Background = 2,
}

pub struct JobSystem {
    shared_state: Arc<SharedState>,
    workers: Mutex<Vec<JoinHandle<()>>>,
    worker_count: usize,
}

struct SharedState {
    queues: Mutex<JobQueues>,
    wake_signal: Condvar,
    interactive_queued: AtomicUsize,
    high_priority_queued: AtomicUsize,
    background_worker_limit: AtomicUsize,
}

struct DelayedJob {
    run_at: Instant,
    sequence: u64,
    priority: JobPriority,
    job: BoxedJob,
}

struct JobQueues {
    interactive: VecDeque<BoxedJob>,
    simulation: VecDeque<BoxedJob>,
    background: VecDeque<BoxedJob>,
    delayed: BinaryHeap<DelayedJob>,
    next_delayed_sequence: u64,
    timer_waiter_deadline: Option<Instant>,
    active_background_workers: usize,
    max_background_workers: usize,
    shutdown_requested: bool,
}

struct BackgroundSlotGuard {
    shared_state: Arc<SharedState>,
}

struct ParallelBatchState {
    next_batch_index: AtomicUsize,
    panicked: AtomicBool,
    first_panic: Mutex<Option<Box<dyn Any + Send + 'static>>>,
    remaining_helpers: Mutex<usize>,
    completion_signal: Condvar,
}

struct SendMutPtr<T>(*mut T);

struct HelperCompletionGuard {
    batch_state: Arc<ParallelBatchState>,
}

struct ParallelScopeGuard<'system> {
    job_system: &'system JobSystem,
    priority: JobPriority,
    batch_state: Arc<ParallelBatchState>,
    active: bool,
}

unsafe impl<T: Send> Send for SendMutPtr<T> {}
unsafe impl<T: Send> Sync for SendMutPtr<T> {}

impl<T> Clone for SendMutPtr<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for SendMutPtr<T> {}

impl PartialEq for DelayedJob {
    fn eq(&self, other: &Self) -> bool {
        self.run_at == other.run_at && self.sequence == other.sequence
    }
}

impl Eq for DelayedJob {}

impl PartialOrd for DelayedJob {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}

impl Ord for DelayedJob {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        other
            .run_at
            .cmp(&self.run_at)
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

impl SharedState {
    fn sync_queued_counters(&self, queues: &JobQueues) {
        let interactive_count = queues.interactive.len();
        let high_priority_count = interactive_count + queues.simulation.len();
        self.interactive_queued
            .store(interactive_count, Ordering::Release);
        self.high_priority_queued
            .store(high_priority_count, Ordering::Release);
    }
}

impl Drop for BackgroundSlotGuard {
    fn drop(&mut self) {
        let wake_one = {
            let mut queues = self.shared_state.queues.lock();
            queues.active_background_workers =
                queues.active_background_workers.saturating_sub(1);
            !queues.shutdown_requested
                && !queues.background.is_empty()
                && queues.active_background_workers < queues.max_background_workers
        };
        if wake_one {
            self.shared_state.wake_signal.notify_one();
        }
    }
}

impl JobQueues {
    fn new(max_background_workers: usize) -> Self {
        Self {
            interactive: VecDeque::new(),
            simulation: VecDeque::new(),
            background: VecDeque::new(),
            delayed: BinaryHeap::new(),
            next_delayed_sequence: 0,
            timer_waiter_deadline: None,
            active_background_workers: 0,
            max_background_workers: max_background_workers.max(1),
            shutdown_requested: false,
        }
    }

    fn has_eligible_job(&self) -> bool {
        !self.interactive.is_empty()
            || !self.simulation.is_empty()
            || (!self.background.is_empty()
                && self.active_background_workers < self.max_background_workers)
    }

    fn push(&mut self, priority: JobPriority, job: BoxedJob) {
        match priority {
            JobPriority::Interactive => self.interactive.push_back(job),
            JobPriority::Simulation => self.simulation.push_back(job),
            JobPriority::Background => self.background.push_back(job),
        }
    }

    fn push_front(&mut self, priority: JobPriority, job: BoxedJob) {
        match priority {
            JobPriority::Interactive => self.interactive.push_front(job),
            JobPriority::Simulation => self.simulation.push_front(job),
            JobPriority::Background => self.background.push_front(job),
        }
    }

    fn promote_due_delayed(&mut self, now: Instant) -> usize {
        let mut promoted = 0;
        while let Some(entry) = self.delayed.peek() {
            if entry.run_at > now {
                break;
            }
            if let Some(due) = self.delayed.pop() {
                self.push(due.priority, due.job);
                promoted += 1;
            }
        }
        promoted
    }

    fn pop_highest_priority(&mut self) -> Option<(JobPriority, BoxedJob)> {
        if let Some(job) = self.interactive.pop_front() {
            return Some((JobPriority::Interactive, job));
        }
        if let Some(job) = self.simulation.pop_front() {
            return Some((JobPriority::Simulation, job));
        }
        if self.active_background_workers < self.max_background_workers
            && let Some(job) = self.background.pop_front()
        {
            self.active_background_workers += 1;
            return Some((JobPriority::Background, job));
        }
        None
    }

    fn pop_at_least(&mut self, minimum_priority: JobPriority) -> Option<BoxedJob> {
        if let Some(job) = self.interactive.pop_front() {
            return Some(job);
        }
        if minimum_priority >= JobPriority::Simulation
            && let Some(job) = self.simulation.pop_front()
        {
            return Some(job);
        }
        if minimum_priority >= JobPriority::Background
            && let Some(job) = self.background.pop_front()
        {
            return Some(job);
        }
        None
    }
}

impl ParallelBatchState {
    fn new(helper_count: usize) -> Self {
        Self {
            next_batch_index: AtomicUsize::new(0),
            panicked: AtomicBool::new(false),
            first_panic: Mutex::new(None),
            remaining_helpers: Mutex::new(helper_count),
            completion_signal: Condvar::new(),
        }
    }

    fn record_panic(&self, payload: Box<dyn Any + Send + 'static>) {
        self.panicked.store(true, Ordering::Release);
        let mut slot = self.first_panic.lock();
        if slot.is_none() {
            *slot = Some(payload);
        }
    }

    fn take_panic(&self) -> Option<Box<dyn Any + Send + 'static>> {
        self.first_panic.lock().take()
    }
}

impl Drop for HelperCompletionGuard {
    fn drop(&mut self) {
        let mut remaining = self.batch_state.remaining_helpers.lock();
        *remaining = remaining.saturating_sub(1);
        if *remaining == 0 {
            self.batch_state.completion_signal.notify_all();
        }
    }
}

impl ParallelScopeGuard<'_> {
    fn wait_for_helpers(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        loop {
            if *self.batch_state.remaining_helpers.lock() == 0 {
                break;
            }
            if self.job_system.try_run_one_queued_job_at_least(self.priority) {
                continue;
            }
            let mut remaining = self.batch_state.remaining_helpers.lock();
            if *remaining > 0 {
                self.batch_state.completion_signal.wait(&mut remaining);
            }
        }
    }
}

impl Drop for ParallelScopeGuard<'_> {
    fn drop(&mut self) {
        self.wait_for_helpers();
    }
}

impl JobSystem {
    pub fn new(worker_count: usize) -> Self {
        let resolved_worker_count = worker_count.max(1);
        let max_background_workers = (resolved_worker_count / 2).max(1);
        let shared_state = Arc::new(SharedState {
            queues: Mutex::new(JobQueues::new(max_background_workers)),
            wake_signal: Condvar::new(),
            interactive_queued: AtomicUsize::new(0),
            high_priority_queued: AtomicUsize::new(0),
            background_worker_limit: AtomicUsize::new(max_background_workers),
        });
        let mut workers = Vec::with_capacity(resolved_worker_count);
        for worker_index in 0..resolved_worker_count {
            let thread_name = format!("vox-job-{worker_index}");
            let worker_shared_state = Arc::clone(&shared_state);
            let worker_thread_name = thread_name.clone();
            let handle = thread::Builder::new()
                .name(thread_name)
                .spawn(move || {
                    crate::voxel_hydrology_stream::lower_background_thread_priority();
                    vox_tracy::set_thread_name(&worker_thread_name);
                    worker_loop(worker_shared_state);
                })
                .expect("Failed to spawn vox-job worker thread");
            workers.push(handle);
        }
        Self {
            shared_state,
            workers: Mutex::new(workers),
            worker_count: resolved_worker_count,
        }
    }

    pub fn default_for_machine() -> Self {
        Self::with_max_workers(DEFAULT_MAX_WORKER_COUNT)
    }

    pub fn with_max_workers(max_worker_count: usize) -> Self {
        Self::new(default_worker_count(max_worker_count))
    }

    pub fn worker_count(&self) -> usize {
        self.worker_count
    }

    pub fn background_worker_limit(&self) -> usize {
        self.shared_state
            .background_worker_limit
            .load(Ordering::Acquire)
    }

    pub fn set_background_worker_limit(&self, configured_limit: u32) {
        let resolved_limit = if configured_limit == 0 {
            (self.worker_count / 2).max(1)
        } else {
            (configured_limit as usize).clamp(1, self.worker_count)
        };
        let wake_workers = {
            let mut queues = self.shared_state.queues.lock();
            let previous_limit = queues.max_background_workers;
            queues.max_background_workers = resolved_limit;
            self.shared_state
                .background_worker_limit
                .store(resolved_limit, Ordering::Release);
            !queues.shutdown_requested
                && resolved_limit > previous_limit
                && !queues.background.is_empty()
        };
        if wake_workers {
            self.shared_state.wake_signal.notify_all();
        }
    }

    pub fn submit<F>(&self, priority: JobPriority, job: F) -> bool
    where
        F: FnOnce() + Send + 'static,
    {
        let mut queues = self.shared_state.queues.lock();
        if queues.shutdown_requested {
            return false;
        }
        queues.push(priority, Box::new(job));
        self.shared_state.sync_queued_counters(&queues);
        let should_notify = priority != JobPriority::Background
            || queues.active_background_workers < queues.max_background_workers;
        drop(queues);
        if should_notify {
            self.shared_state.wake_signal.notify_one();
        }
        true
    }

    pub fn submit_after<F>(&self, delay: Duration, priority: JobPriority, job: F) -> bool
    where
        F: FnOnce() + Send + 'static,
    {
        if delay.is_zero() {
            return self.submit(priority, job);
        }
        let mut queues = self.shared_state.queues.lock();
        if queues.shutdown_requested {
            return false;
        }
        let run_at = Instant::now() + delay;
        let sequence = queues.next_delayed_sequence;
        queues.next_delayed_sequence = queues.next_delayed_sequence.wrapping_add(1);
        queues.delayed.push(DelayedJob {
            run_at,
            sequence,
            priority,
            job: Box::new(job),
        });
        let wake_all = queues
            .timer_waiter_deadline
            .is_some_and(|deadline| run_at < deadline);
        let wake_one = queues.timer_waiter_deadline.is_none();
        drop(queues);
        if wake_all {
            self.shared_state.wake_signal.notify_all();
        } else if wake_one {
            self.shared_state.wake_signal.notify_one();
        }
        true
    }

    pub fn parallel_map<T, R, F>(
        &self,
        priority: JobPriority,
        items: &[T],
        minimum_batch_size: usize,
        map_item: F,
    ) -> Vec<R>
    where
        T: Sync,
        R: Send,
        F: Fn(&T) -> R + Sync,
    {
        if items.is_empty() {
            return Vec::new();
        }
        let effective_batch_size = minimum_batch_size.max(1);
        let batch_count = items.len().div_ceil(effective_batch_size);
        if batch_count <= 1 {
            return items.iter().map(map_item).collect();
        }
        let _zone = vox_tracy::zone_span("job_dispatch");
        let max_helpers = if priority == JobPriority::Background {
            self.background_worker_limit().saturating_sub(1)
        } else {
            self.worker_count
        };
        let helper_count = (batch_count - 1).min(max_helpers);
        let mut output_slots: Vec<Option<R>> =
            std::iter::repeat_with(|| None).take(items.len()).collect();
        let output_ptr = SendMutPtr(output_slots.as_mut_ptr());
        let map_reference = &map_item;
        let batch_state = Arc::new(ParallelBatchState::new(helper_count));
        if helper_count == 0 {
            execute_parallel_batches(
                self,
                priority,
                &batch_state,
                items,
                effective_batch_size,
                batch_count,
                map_reference,
                output_ptr,
            );
            if let Some(payload) = batch_state.take_panic() {
                resume_unwind(payload);
            }
            return output_slots
                .into_iter()
                .map(|slot| slot.expect("parallel_map output slot missing"))
                .collect();
        }
        let mut scope_guard = ParallelScopeGuard {
            job_system: self,
            priority,
            batch_state: Arc::clone(&batch_state),
            active: false,
        };
        let mut prepared_helpers = Vec::with_capacity(helper_count);
        for _ in 0..helper_count {
            let helper_batch_state = Arc::clone(&batch_state);
            let helper_job: Box<dyn FnOnce() + Send + '_> = Box::new(move || {
                let _completion_guard = HelperCompletionGuard {
                    batch_state: Arc::clone(&helper_batch_state),
                };
                execute_parallel_batches(
                    self,
                    priority,
                    &helper_batch_state,
                    items,
                    effective_batch_size,
                    batch_count,
                    map_reference,
                    output_ptr,
                );
            });
            prepared_helpers.push(unsafe { erase_job_lifetime(helper_job) });
        }
        let wake_count = {
            let mut queues = self.shared_state.queues.lock();
            if queues.shutdown_requested {
                drop(queues);
                drop(prepared_helpers);
                return items.iter().map(map_item).collect();
            }
            for helper_job in prepared_helpers {
                queues.push_front(priority, helper_job);
            }
            self.shared_state.sync_queued_counters(&queues);
            scope_guard.active = true;
            if priority == JobPriority::Background {
                queues
                    .max_background_workers
                    .saturating_sub(queues.active_background_workers)
                    .min(helper_count)
            } else {
                helper_count
            }
        };
        if wake_count == 1 {
            self.shared_state.wake_signal.notify_one();
        } else if wake_count > 1 {
            self.shared_state.wake_signal.notify_all();
        }
        execute_parallel_batches(
            self,
            priority,
            &batch_state,
            items,
            effective_batch_size,
            batch_count,
            map_reference,
            output_ptr,
        );
        scope_guard.wait_for_helpers();
        if let Some(payload) = batch_state.take_panic() {
            resume_unwind(payload);
        }
        output_slots
            .into_iter()
            .map(|slot| slot.expect("parallel_map output slot missing"))
            .collect()
    }

    pub fn parallel_for_each_mut<T, F>(
        &self,
        priority: JobPriority,
        items: &mut [T],
        minimum_batch_size: usize,
        process_item: F,
    ) where
        T: Send,
        F: Fn(&mut T) + Sync,
    {
        if items.is_empty() {
            return;
        }
        let effective_batch_size = minimum_batch_size.max(1);
        let batch_count = items.len().div_ceil(effective_batch_size);
        if batch_count <= 1 {
            for item in items {
                process_item(item);
            }
            return;
        }
        let _zone = vox_tracy::zone_span("job_dispatch");
        let item_count = items.len();
        let max_helpers = if priority == JobPriority::Background {
            self.background_worker_limit().saturating_sub(1)
        } else {
            self.worker_count
        };
        let helper_count = (batch_count - 1).min(max_helpers);
        let items_ptr = SendMutPtr(items.as_mut_ptr());
        let process_reference = &process_item;
        let batch_state = Arc::new(ParallelBatchState::new(helper_count));
        if helper_count == 0 {
            execute_parallel_mut_batches(
                self,
                priority,
                &batch_state,
                item_count,
                effective_batch_size,
                batch_count,
                process_reference,
                items_ptr,
            );
            if let Some(payload) = batch_state.take_panic() {
                resume_unwind(payload);
            }
            return;
        }
        let mut scope_guard = ParallelScopeGuard {
            job_system: self,
            priority,
            batch_state: Arc::clone(&batch_state),
            active: false,
        };
        let mut prepared_helpers = Vec::with_capacity(helper_count);
        for _ in 0..helper_count {
            let helper_batch_state = Arc::clone(&batch_state);
            let helper_job: Box<dyn FnOnce() + Send + '_> = Box::new(move || {
                let _completion_guard = HelperCompletionGuard {
                    batch_state: Arc::clone(&helper_batch_state),
                };
                execute_parallel_mut_batches(
                    self,
                    priority,
                    &helper_batch_state,
                    item_count,
                    effective_batch_size,
                    batch_count,
                    process_reference,
                    items_ptr,
                );
            });
            prepared_helpers.push(unsafe { erase_job_lifetime(helper_job) });
        }
        let wake_count = {
            let mut queues = self.shared_state.queues.lock();
            if queues.shutdown_requested {
                drop(queues);
                drop(prepared_helpers);
                for item in items {
                    process_item(item);
                }
                return;
            }
            for helper_job in prepared_helpers {
                queues.push_front(priority, helper_job);
            }
            self.shared_state.sync_queued_counters(&queues);
            scope_guard.active = true;
            if priority == JobPriority::Background {
                queues
                    .max_background_workers
                    .saturating_sub(queues.active_background_workers)
                    .min(helper_count)
            } else {
                helper_count
            }
        };
        if wake_count == 1 {
            self.shared_state.wake_signal.notify_one();
        } else if wake_count > 1 {
            self.shared_state.wake_signal.notify_all();
        }
        execute_parallel_mut_batches(
            self,
            priority,
            &batch_state,
            item_count,
            effective_batch_size,
            batch_count,
            process_reference,
            items_ptr,
        );
        scope_guard.wait_for_helpers();
        if let Some(payload) = batch_state.take_panic() {
            resume_unwind(payload);
        }
    }

    pub fn shutdown(&self) {
        {
            let mut queues = self.shared_state.queues.lock();
            queues.shutdown_requested = true;
            queues.delayed.clear();
            queues.timer_waiter_deadline = None;
            self.shared_state.sync_queued_counters(&queues);
        }
        self.shared_state.wake_signal.notify_all();
        let handles = std::mem::take(&mut *self.workers.lock());
        for handle in handles {
            let _ = handle.join();
        }
    }

    fn yield_for_higher_priority(&self, current_priority: JobPriority) {
        match current_priority {
            JobPriority::Interactive => {}
            JobPriority::Simulation => {
                if self.shared_state.interactive_queued.load(Ordering::Acquire) > 0 {
                    self.try_run_one_queued_job_at_least(JobPriority::Interactive);
                }
            }
            JobPriority::Background => {
                if self
                    .shared_state
                    .high_priority_queued
                    .load(Ordering::Acquire)
                    > 0
                {
                    self.try_run_one_queued_job_at_least(JobPriority::Simulation);
                }
            }
        }
    }

    fn try_run_one_queued_job_at_least(&self, minimum_priority: JobPriority) -> bool {
        let next_job = {
            let mut queues = self.shared_state.queues.lock();
            queues.promote_due_delayed(Instant::now());
            let job = queues.pop_at_least(minimum_priority);
            self.shared_state.sync_queued_counters(&queues);
            job
        };
        let Some(job) = next_job else {
            return false;
        };
        run_boxed_job(job);
        true
    }
}

impl Drop for JobSystem {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn default_worker_count(max_worker_count: usize) -> usize {
    let parallelism = thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1);
    parallelism
        .saturating_sub(DEFAULT_RESERVED_CORES)
        .max(DEFAULT_MIN_WORKER_COUNT)
        .min(max_worker_count.max(1))
}

fn worker_loop(shared_state: Arc<SharedState>) {
    loop {
        let (next_job, wake_all, wake_one) = {
            let mut queues = shared_state.queues.lock();
            loop {
                let promoted = queues.promote_due_delayed(Instant::now());
                if promoted > 0 {
                    shared_state.sync_queued_counters(&queues);
                }
                if let Some((priority, job)) = queues.pop_highest_priority() {
                    shared_state.sync_queued_counters(&queues);
                    let has_eligible_work = queues.has_eligible_job();
                    let wake_all = promoted > 1 && has_eligible_work;
                    let needs_timer_handoff =
                        !queues.delayed.is_empty() && queues.timer_waiter_deadline.is_none();
                    let wake_one = !wake_all && (needs_timer_handoff || has_eligible_work);
                    break (Some((priority, job)), wake_all, wake_one);
                }
                if queues.shutdown_requested {
                    break (None, false, false);
                }
                if let Some(next_deadline) = queues.delayed.peek().map(|entry| entry.run_at)
                    && queues
                        .timer_waiter_deadline
                        .is_none_or(|current| next_deadline < current)
                {
                    queues.timer_waiter_deadline = Some(next_deadline);
                    let _ = shared_state.wake_signal.wait_until(&mut queues, next_deadline);
                    if queues.timer_waiter_deadline == Some(next_deadline) {
                        queues.timer_waiter_deadline = None;
                    }
                } else {
                    shared_state.wake_signal.wait(&mut queues);
                }
            }
        };
        if wake_all {
            shared_state.wake_signal.notify_all();
        } else if wake_one {
            shared_state.wake_signal.notify_one();
        }
        let Some((priority, job)) = next_job else {
            break;
        };
        if priority == JobPriority::Background {
            let _background_guard = BackgroundSlotGuard {
                shared_state: Arc::clone(&shared_state),
            };
            run_boxed_job(job);
        } else {
            run_boxed_job(job);
        }
    }
}

fn run_boxed_job(job: BoxedJob) {
    let _zone = vox_tracy::zone_span("job_worker_execute");
    let _ = catch_unwind(AssertUnwindSafe(job));
}

unsafe fn erase_job_lifetime<'scope>(job: Box<dyn FnOnce() + Send + 'scope>) -> BoxedJob {
    unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + 'scope>, BoxedJob>(job) }
}

fn execute_parallel_batches<T, R, F>(
    job_system: &JobSystem,
    priority: JobPriority,
    batch_state: &ParallelBatchState,
    items: &[T],
    batch_size: usize,
    batch_count: usize,
    map_item: &F,
    output_ptr: SendMutPtr<Option<R>>,
) where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    loop {
        if batch_state.panicked.load(Ordering::Acquire) {
            break;
        }
        job_system.yield_for_higher_priority(priority);
        let batch_index = batch_state.next_batch_index.fetch_add(1, Ordering::Relaxed);
        if batch_index >= batch_count {
            break;
        }
        let start_index = batch_index * batch_size;
        let end_index = (start_index + batch_size).min(items.len());
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            for item_index in start_index..end_index {
                let mapped_value = map_item(&items[item_index]);
                unsafe {
                    *output_ptr.0.add(item_index) = Some(mapped_value);
                }
            }
        }));
        if let Err(payload) = outcome {
            batch_state.record_panic(payload);
            break;
        }
    }
}

fn execute_parallel_mut_batches<T, F>(
    job_system: &JobSystem,
    priority: JobPriority,
    batch_state: &ParallelBatchState,
    item_count: usize,
    batch_size: usize,
    batch_count: usize,
    process_item: &F,
    items_ptr: SendMutPtr<T>,
) where
    T: Send,
    F: Fn(&mut T) + Sync,
{
    loop {
        if batch_state.panicked.load(Ordering::Acquire) {
            break;
        }
        job_system.yield_for_higher_priority(priority);
        let batch_index = batch_state.next_batch_index.fetch_add(1, Ordering::Relaxed);
        if batch_index >= batch_count {
            break;
        }
        let start_index = batch_index * batch_size;
        let end_index = (start_index + batch_size).min(item_count);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            for item_index in start_index..end_index {
                // SAFETY: Each batch_index is claimed uniquely, so item_index ranges are disjoint across workers.
                let item = unsafe { &mut *items_ptr.0.add(item_index) };
                process_item(item);
            }
        }));
        if let Err(payload) = outcome {
            batch_state.record_panic(payload);
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Barrier;

    use super::*;

    #[test]
    fn priority_order_runs_interactive_then_simulation_then_background() {
        let job_system = JobSystem::new(1);
        let gate_started = Arc::new(Barrier::new(2));
        let gate_release = Arc::new(Barrier::new(2));
        let execution_order = Arc::new(Mutex::new(Vec::new()));

        let worker_started = Arc::clone(&gate_started);
        let worker_release = Arc::clone(&gate_release);
        job_system.submit(JobPriority::Interactive, move || {
            worker_started.wait();
            worker_release.wait();
        });
        gate_started.wait();

        for (priority, label) in [
            (JobPriority::Background, "B1"),
            (JobPriority::Simulation, "S1"),
            (JobPriority::Interactive, "I1"),
            (JobPriority::Background, "B2"),
            (JobPriority::Simulation, "S2"),
            (JobPriority::Interactive, "I2"),
        ] {
            let order_ref = Arc::clone(&execution_order);
            job_system.submit(priority, move || {
                order_ref.lock().push(label);
            });
        }

        gate_release.wait();
        job_system.shutdown();

        assert_eq!(
            *execution_order.lock(),
            vec!["I1", "I2", "S1", "S2", "B1", "B2"]
        );
    }

    #[test]
    fn parallel_map_preserves_exact_order_and_values() {
        let job_system = JobSystem::new(4);
        let values: Vec<usize> = (0..257).collect();
        let expected: Vec<usize> = values.iter().map(|value| value * value + 3).collect();

        let mapped_single =
            job_system.parallel_map(JobPriority::Simulation, &values, 1, |value| {
                value * value + 3
            });
        let mapped_chunked =
            job_system.parallel_map(JobPriority::Simulation, &values, 7, |value| {
                value * value + 3
            });

        assert_eq!(mapped_single, expected);
        assert_eq!(mapped_chunked, expected);
    }

    #[test]
    fn parallel_map_handles_empty_and_small_batches() {
        let job_system = JobSystem::new(3);
        let empty: Vec<i32> = Vec::new();
        assert!(
            job_system
                .parallel_map(JobPriority::Background, &empty, 2, |value| value + 1)
                .is_empty()
        );
        assert_eq!(
            job_system.parallel_map(JobPriority::Interactive, &[42], 1, |value| value * 2),
            vec![84]
        );
        assert_eq!(
            job_system.parallel_map(JobPriority::Simulation, &[1, 2, 3], 4, |value| value + 10),
            vec![11, 12, 13]
        );
        assert_eq!(
            job_system.parallel_map(JobPriority::Simulation, &[1, 2, 3], 0, |value| value * 3),
            vec![3, 6, 9]
        );
    }

    #[test]
    fn parallel_map_executes_concurrently_across_workers() {
        let job_system = JobSystem::new(2);
        let barrier = Arc::new(Barrier::new(2));
        let items = [0usize, 1usize];

        let thread_ids =
            job_system.parallel_map(JobPriority::Simulation, &items, 1, |_| {
                barrier.wait();
                thread::current().id()
            });

        let unique_threads: HashSet<_> = thread_ids.into_iter().collect();
        assert_eq!(unique_threads.len(), 2);
    }

    #[test]
    fn parallel_map_propagates_panic_and_keeps_pool_healthy() {
        let job_system = JobSystem::new(2);
        let items: Vec<usize> = (0..16).collect();
        let panic_result = catch_unwind(AssertUnwindSafe(|| {
            job_system.parallel_map(JobPriority::Simulation, &items, 1, |value| {
                if *value == 3 {
                    panic!("expected test panic");
                }
                *value
            })
        }));
        assert!(panic_result.is_err());

        let recovered =
            job_system.parallel_map(JobPriority::Simulation, &[1, 2, 3, 4], 1, |value| value + 1);
        assert_eq!(recovered, vec![2, 3, 4, 5]);
    }

    #[test]
    fn nested_parallel_map_completes_without_deadlock() {
        let job_system = JobSystem::new(1);
        let rows = [1usize, 2usize, 3usize, 4usize];
        let nested_sums =
            job_system.parallel_map(JobPriority::Simulation, &rows, 1, |row| {
                let columns = [1usize, 2usize, 3usize];
                job_system
                    .parallel_map(JobPriority::Simulation, &columns, 1, |column| row * column)
                    .into_iter()
                    .sum::<usize>()
            });
        assert_eq!(nested_sums, vec![6, 12, 18, 24]);
    }

    #[test]
    fn shutdown_is_idempotent_and_safe_for_post_shutdown_calls() {
        assert_eq!(JobSystem::new(0).worker_count(), 1);
        assert!(JobSystem::default_for_machine().worker_count() >= 1);

        let job_system = JobSystem::new(2);
        job_system.shutdown();
        job_system.shutdown();

        let executed = Arc::new(AtomicBool::new(false));
        let executed_clone = Arc::clone(&executed);
        assert!(!job_system.submit(JobPriority::Interactive, move || {
            executed_clone.store(true, Ordering::Release);
        }));
        assert!(!executed.load(Ordering::Acquire));

        let fallback =
            job_system.parallel_map(JobPriority::Simulation, &[2, 4, 6], 1, |value| value / 2);
        assert_eq!(fallback, vec![1, 2, 3]);
    }

    #[test]
    fn submit_after_executes_in_deadline_order_and_handles_earlier_insert() {
        for worker_count in [1usize, 2usize] {
            let job_system = JobSystem::new(worker_count);
            let order = Arc::new(Mutex::new(Vec::new()));
            let completed = Arc::new((Mutex::new(0usize), Condvar::new()));

            let late_order = Arc::clone(&order);
            let late_completed = Arc::clone(&completed);
            assert!(job_system.submit_after(
                Duration::from_millis(80),
                JobPriority::Simulation,
                move || {
                    late_order.lock().push("late");
                    let mut count = late_completed.0.lock();
                    *count += 1;
                    late_completed.1.notify_all();
                },
            ));

            let early_order = Arc::clone(&order);
            let early_completed = Arc::clone(&completed);
            assert!(job_system.submit_after(
                Duration::from_millis(15),
                JobPriority::Simulation,
                move || {
                    early_order.lock().push("early");
                    let mut count = early_completed.0.lock();
                    *count += 1;
                    early_completed.1.notify_all();
                },
            ));

            let mut count = completed.0.lock();
            while *count < 2 {
                completed.1.wait(&mut count);
            }
            drop(count);
            job_system.shutdown();
            assert_eq!(*order.lock(), vec!["early", "late"]);
        }
    }

    #[test]
    fn shutdown_cancels_pending_delayed_jobs_without_waiting() {
        let job_system = JobSystem::new(2);
        let executed = Arc::new(AtomicBool::new(false));
        let executed_clone = Arc::clone(&executed);
        assert!(job_system.submit_after(
            Duration::from_secs(10),
            JobPriority::Background,
            move || {
                executed_clone.store(true, Ordering::Release);
            },
        ));
        let start = Instant::now();
        job_system.shutdown();
        assert!(start.elapsed() < Duration::from_millis(500));
        assert!(!executed.load(Ordering::Acquire));
    }

    #[test]
    fn parallel_for_each_mut_mutates_every_element_in_place() {
        let job_system = JobSystem::new(4);
        let mut empty: Vec<i32> = Vec::new();
        job_system.parallel_for_each_mut(JobPriority::Background, &mut empty, 2, |value| {
            *value += 1;
        });

        let mut single = vec![5];
        job_system.parallel_for_each_mut(JobPriority::Simulation, &mut single, 4, |value| {
            *value *= 3;
        });
        assert_eq!(single, vec![15]);

        let mut values: Vec<usize> = (0..129).collect();
        job_system.parallel_for_each_mut(JobPriority::Simulation, &mut values, 5, |value| {
            *value = *value * 2 + 1;
        });
        let expected: Vec<usize> = (0..129).map(|value| value * 2 + 1).collect();
        assert_eq!(values, expected);

        let panic_result = catch_unwind(AssertUnwindSafe(|| {
            job_system.parallel_for_each_mut(JobPriority::Simulation, &mut values, 4, |value| {
                if *value == 11 {
                    panic!("expected mut panic");
                }
                *value += 1;
            });
        }));
        assert!(panic_result.is_err());
        job_system.shutdown();
    }

    #[test]
    fn background_concurrency_cap_reserves_workers_for_higher_priority() {
        let job_system = JobSystem::new(4);
        assert_eq!(job_system.background_worker_limit(), 2);

        let background_started = Arc::new((Mutex::new(0usize), Condvar::new()));
        let release_background = Arc::new((Mutex::new(false), Condvar::new()));
        let peak_background = Arc::new(AtomicUsize::new(0));
        let active_background = Arc::new(AtomicUsize::new(0));

        for _ in 0..4 {
            let started = Arc::clone(&background_started);
            let release = Arc::clone(&release_background);
            let peak = Arc::clone(&peak_background);
            let active = Arc::clone(&active_background);
            assert!(job_system.submit(JobPriority::Background, move || {
                let current = active.fetch_add(1, Ordering::AcqRel) + 1;
                peak.fetch_max(current, Ordering::AcqRel);
                {
                    let mut count = started.0.lock();
                    *count += 1;
                    started.1.notify_all();
                }
                let mut can_finish = release.0.lock();
                while !*can_finish {
                    release.1.wait(&mut can_finish);
                }
                active.fetch_sub(1, Ordering::AcqRel);
            }));
        }

        {
            let mut count = background_started.0.lock();
            while *count < 2 {
                background_started.1.wait(&mut count);
            }
        }

        let simulation_done = Arc::new((Mutex::new(false), Condvar::new()));
        let simulation_done_signal = Arc::clone(&simulation_done);
        assert!(job_system.submit(JobPriority::Simulation, move || {
            let mut done = simulation_done_signal.0.lock();
            *done = true;
            simulation_done_signal.1.notify_all();
        }));
        {
            let mut done = simulation_done.0.lock();
            let timeout = Duration::from_secs(2);
            while !*done {
                let result = simulation_done.1.wait_for(&mut done, timeout);
                assert!(!result.timed_out(), "simulation job starved by background");
            }
        }

        assert!(peak_background.load(Ordering::Acquire) <= 2);

        {
            let mut can_finish = release_background.0.lock();
            *can_finish = true;
            release_background.1.notify_all();
        }
        job_system.shutdown();
        assert_eq!(*background_started.0.lock(), 4);
    }

    #[test]
    fn nested_background_parallel_for_each_mut_never_deadlocks_under_cap() {
        let job_system = Arc::new(JobSystem::new(4));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let inner_system = Arc::clone(&job_system);
        let done_signal = Arc::clone(&done);
        assert!(job_system.submit(JobPriority::Background, move || {
            let mut values: Vec<usize> = (0..64).collect();
            inner_system.parallel_for_each_mut(
                JobPriority::Background,
                &mut values,
                4,
                |value| {
                    *value *= 2;
                },
            );
            assert_eq!(values[10], 20);
            let mut finished = done_signal.0.lock();
            *finished = true;
            done_signal.1.notify_all();
        }));
        let mut finished = done.0.lock();
        while !*finished {
            let result = done.1.wait_for(&mut finished, Duration::from_secs(5));
            assert!(!result.timed_out(), "nested background job deadlocked");
        }
        drop(finished);
        job_system.shutdown();
    }

    #[test]
    fn set_background_worker_limit_updates_live_and_wakes_queued_background() {
        let job_system = JobSystem::new(4);
        assert_eq!(job_system.background_worker_limit(), 2);
        job_system.set_background_worker_limit(1);
        assert_eq!(job_system.background_worker_limit(), 1);

        let started = Arc::new((Mutex::new(0usize), Condvar::new()));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        for _ in 0..2 {
            let started_signal = Arc::clone(&started);
            let release_signal = Arc::clone(&release);
            assert!(job_system.submit(JobPriority::Background, move || {
                {
                    let mut count = started_signal.0.lock();
                    *count += 1;
                    started_signal.1.notify_all();
                }
                let mut open = release_signal.0.lock();
                while !*open {
                    release_signal.1.wait(&mut open);
                }
            }));
        }

        {
            let mut count = started.0.lock();
            while *count < 1 {
                started.1.wait(&mut count);
            }
            let wait = started.1.wait_for(&mut count, Duration::from_millis(40));
            assert!(wait.timed_out());
            assert_eq!(*count, 1);
        }

        job_system.set_background_worker_limit(0);
        assert_eq!(job_system.background_worker_limit(), 2);
        {
            let mut count = started.0.lock();
            while *count < 2 {
                let wait = started.1.wait_for(&mut count, Duration::from_secs(2));
                assert!(!wait.timed_out());
            }
        }
        {
            let mut open = release.0.lock();
            *open = true;
            release.1.notify_all();
        }
        job_system.shutdown();
    }
}
