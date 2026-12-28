use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use parking_lot::{Condvar, Mutex};

use crate::voxel_multiblock::{LargeArea, LargeAreaJob, MultiblockRegistry, StructureCell};
use crate::voxel_types::ChunkCoordinate;

const MAX_REMEMBERED_COLUMNS: usize = 1 << 16;

#[derive(Default)]
struct AreaQueue {
    jobs: VecDeque<LargeAreaJob>,
    finished: Vec<LargeArea>,
    stop_requested: bool,
}

#[derive(Default)]
struct AreaExchange {
    queue: Mutex<AreaQueue>,
    job_condvar: Condvar,
}

pub(crate) struct LargeAreaStream {
    exchange: Arc<AreaExchange>,
    requested: HashSet<StructureCell>,
    ready_columns: HashSet<[i32; 2]>,
    builder: Option<JoinHandle<()>>,
}

impl LargeAreaStream {
    pub(crate) fn spawn(on_area_finished: impl Fn() + Send + 'static) -> Self {
        let exchange = Arc::new(AreaExchange::default());
        let builder_exchange = Arc::clone(&exchange);
        let builder = thread::Builder::new()
            .name("vox-large-areas".to_owned())
            .spawn(move || {
                crate::voxel_hydrology_stream::lower_background_thread_priority();
                vox_tracy::set_thread_name("vox-large-areas");
                run_builder(&builder_exchange, on_area_finished);
            })
            .expect("falha ao iniciar thread vox-large-areas");
        Self {
            exchange,
            requested: HashSet::new(),
            ready_columns: HashSet::new(),
            builder: Some(builder),
        }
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
        if !new_jobs.is_empty() {
            self.exchange.queue.lock().jobs.extend(new_jobs);
            self.exchange.job_condvar.notify_one();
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
        self.exchange.queue.lock().stop_requested = true;
        self.exchange.job_condvar.notify_one();
        if let Some(builder) = self.builder.take() {
            let _ = builder.join();
        }
    }
}

fn run_builder(exchange: &AreaExchange, on_area_finished: impl Fn()) {
    while let Some(job) = wait_for_job(exchange) {
        let area = {
            let _zone = vox_tracy::zone_span("large_area_build");
            job.build()
        };
        exchange.queue.lock().finished.push(area);
        on_area_finished();
    }
}

fn wait_for_job(exchange: &AreaExchange) -> Option<LargeAreaJob> {
    let mut queue = exchange.queue.lock();
    loop {
        if queue.stop_requested {
            return None;
        }
        if let Some(job) = queue.jobs.pop_front() {
            return Some(job);
        }
        exchange.job_condvar.wait(&mut queue);
    }
}
