use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

use crate::job_system::{JobPriority, JobSystem};
use crate::voxel_multiblock::{LargeArea, LargeAreaJob, MultiblockRegistry, StructureCell};
use crate::voxel_types::ChunkCoordinate;

const MAX_REMEMBERED_COLUMNS: usize = 1 << 16;

type AreaFinishedCallback = Box<dyn FnMut() + Send>;

#[derive(Default)]
struct AreaQueue {
    finished: Vec<LargeArea>,
    in_flight: usize,
    stop_requested: bool,
}

struct AreaExchange {
    queue: Mutex<AreaQueue>,
    idle_condvar: Condvar,
    on_area_finished: Mutex<AreaFinishedCallback>,
}

pub(crate) struct LargeAreaStream {
    job_system: Arc<JobSystem>,
    exchange: Arc<AreaExchange>,
    requested: HashSet<StructureCell>,
    ready_columns: HashSet<[i32; 2]>,
    dispatch_delay_ms: Arc<AtomicU64>,
}

struct AreaJobGuard {
    exchange: Arc<AreaExchange>,
}

impl LargeAreaStream {
    pub(crate) fn spawn(
        job_system: Arc<JobSystem>,
        on_area_finished: impl Fn() + Send + 'static,
    ) -> Self {
        let exchange = Arc::new(AreaExchange {
            queue: Mutex::new(AreaQueue::default()),
            idle_condvar: Condvar::new(),
            on_area_finished: Mutex::new(Box::new(on_area_finished)),
        });
        Self {
            job_system,
            exchange,
            requested: HashSet::new(),
            ready_columns: HashSet::new(),
            dispatch_delay_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    pub(crate) fn delay_handle(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.dispatch_delay_ms)
    }

    pub(crate) fn is_ready(
        &mut self,
        registry: &Mutex<MultiblockRegistry>,
        coordinate: ChunkCoordinate,
    ) -> bool {
        let column = [coordinate[0], coordinate[2]];
        if self.ready_columns.contains(&column) {
            return true;
        }
        let jobs = {
            let mut registry = registry.lock();
            if registry.can_prepare_large_areas() {
                registry.missing_large_areas(&[coordinate])
            } else {
                Vec::new()
            }
        };
        if jobs.is_empty() {
            if self.ready_columns.len() >= MAX_REMEMBERED_COLUMNS {
                self.ready_columns.clear();
            }
            self.ready_columns.insert(column);
            return true;
        }
        let new_jobs: Vec<LargeAreaJob> = jobs
            .into_iter()
            .filter(|job| self.requested.insert(job.cell()))
            .collect();
        for job in new_jobs {
            let cell = job.cell();
            let accepted = {
                let mut queue = self.exchange.queue.lock();
                if queue.stop_requested {
                    false
                } else {
                    queue.in_flight += 1;
                    true
                }
            };
            if !accepted {
                self.requested.remove(&cell);
                continue;
            }
            let exchange = Arc::clone(&self.exchange);
            let delay_ms = self.dispatch_delay_ms.load(Ordering::Relaxed);
            let work = move || {
                let _guard = AreaJobGuard {
                    exchange: Arc::clone(&exchange),
                };
                if exchange.queue.lock().stop_requested {
                    return;
                }
                let area = {
                    let _zone = vox_tracy::zone_span("large_area_build");
                    job.build()
                };
                let mut queue = exchange.queue.lock();
                if queue.stop_requested {
                    return;
                }
                queue.finished.push(area);
                drop(queue);
                (exchange.on_area_finished.lock())();
            };
            let submitted = if delay_ms > 0 {
                self.job_system.submit_after(
                    Duration::from_millis(delay_ms),
                    JobPriority::Simulation,
                    work,
                )
            } else {
                self.job_system.submit(JobPriority::Simulation, work)
            };
            if !submitted {
                self.requested.remove(&cell);
                let mut queue = self.exchange.queue.lock();
                queue.in_flight = queue.in_flight.saturating_sub(1);
                if queue.in_flight == 0 {
                    self.exchange.idle_condvar.notify_all();
                }
            }
        }
        false
    }

    pub(crate) fn collect(&mut self, registry: &Mutex<MultiblockRegistry>) -> bool {
        if self.requested.is_empty() {
            return false;
        }
        let finished = std::mem::take(&mut self.exchange.queue.lock().finished);
        if finished.is_empty() {
            return false;
        }
        let mut registry = registry.lock();
        for area in finished {
            self.requested.remove(&area.cell());
            registry.insert_large_area(area);
        }
        true
    }
}

impl Drop for LargeAreaStream {
    fn drop(&mut self) {
        let mut queue = self.exchange.queue.lock();
        queue.stop_requested = true;
        while queue.in_flight > 0 {
            self.exchange.idle_condvar.wait(&mut queue);
        }
    }
}

impl Drop for AreaJobGuard {
    fn drop(&mut self) {
        let mut queue = self.exchange.queue.lock();
        queue.in_flight = queue.in_flight.saturating_sub(1);
        if queue.in_flight == 0 {
            self.exchange.idle_condvar.notify_all();
        }
    }
}
