#[derive(Clone, Debug, Default)]
pub struct GpuTimestampSample {
    pub name: &'static str,
    pub start_ticks: u64,
    pub end_ticks: u64,
}

#[derive(Clone, Debug)]
pub struct GpuTimestampPool {
    timestamp_period_ns: f32,
    samples: Vec<GpuTimestampSample>,
}

impl GpuTimestampPool {
    pub fn new(timestamp_period_ns: f32, capacity: usize) -> Self {
        Self {
            timestamp_period_ns,
            samples: Vec::with_capacity(capacity),
        }
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn push_sample(&mut self, name: &'static str, start_ticks: u64, end_ticks: u64) {
        self.samples.push(GpuTimestampSample {
            name,
            start_ticks,
            end_ticks,
        });
    }

    pub fn duration_ms(&self, sample: &GpuTimestampSample) -> f64 {
        let delta_ticks = sample.end_ticks.saturating_sub(sample.start_ticks);
        (delta_ticks as f64) * (self.timestamp_period_ns as f64) * 1e-6
    }

    pub fn samples(&self) -> &[GpuTimestampSample] {
        &self.samples
    }
}
