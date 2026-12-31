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

#[cfg(feature = "tracy")]
pub struct TracyGpuContext {
    context: Option<tracy_client::GpuContext>,
}

#[cfg(not(feature = "tracy"))]
pub struct TracyGpuContext;

#[cfg(feature = "tracy")]
pub struct TracyGpuSpan {
    span: Option<tracy_client::GpuSpan>,
}

#[cfg(not(feature = "tracy"))]
pub struct TracyGpuSpan;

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

impl TracyGpuContext {
    pub fn new_vulkan(name: &str, initial_gpu_timestamp: i64, timestamp_period_ns: f32) -> Self {
        #[cfg(feature = "tracy")]
        {
            let context = tracy_client::Client::running().and_then(|client| {
                client
                    .new_gpu_context(
                        Some(name),
                        tracy_client::GpuContextType::Vulkan,
                        initial_gpu_timestamp,
                        timestamp_period_ns,
                    )
                    .ok()
            });
            Self { context }
        }
        #[cfg(not(feature = "tracy"))]
        {
            let _ = (name, initial_gpu_timestamp, timestamp_period_ns);
            Self
        }
    }

    #[track_caller]
    pub fn begin_span(&self, name: &'static str) -> TracyGpuSpan {
        #[cfg(feature = "tracy")]
        {
            let location = core::panic::Location::caller();
            let span = self
                .context
                .as_ref()
                .and_then(|ctx| ctx.span_alloc(name, name, location.file(), location.line()).ok());
            TracyGpuSpan { span }
        }
        #[cfg(not(feature = "tracy"))]
        {
            let _ = name;
            TracyGpuSpan
        }
    }

    pub fn sync_gpu_time(&self, gpu_timestamp: i64) {
        #[cfg(feature = "tracy")]
        {
            if let Some(ctx) = self.context.as_ref() {
                ctx.sync_gpu_time(gpu_timestamp);
            }
        }
        #[cfg(not(feature = "tracy"))]
        {
            let _ = gpu_timestamp;
        }
    }
}

impl TracyGpuSpan {
    pub fn empty() -> Self {
        #[cfg(feature = "tracy")]
        {
            Self { span: None }
        }
        #[cfg(not(feature = "tracy"))]
        {
            Self
        }
    }

    pub fn end_zone(&mut self) {
        #[cfg(feature = "tracy")]
        {
            if let Some(span) = self.span.as_mut() {
                span.end_zone();
            }
        }
    }

    pub fn upload_timestamp_start(&self, start_timestamp: i64) {
        #[cfg(feature = "tracy")]
        {
            if let Some(span) = self.span.as_ref() {
                span.upload_timestamp_start(start_timestamp);
            }
        }
        #[cfg(not(feature = "tracy"))]
        {
            let _ = start_timestamp;
        }
    }

    pub fn upload_timestamp_end(&self, end_timestamp: i64) {
        #[cfg(feature = "tracy")]
        {
            if let Some(span) = self.span.as_ref() {
                span.upload_timestamp_end(end_timestamp);
            }
        }
        #[cfg(not(feature = "tracy"))]
        {
            let _ = end_timestamp;
        }
    }
}

pub fn upload_monotonic_gpu_spans(completed: &[(TracyGpuSpan, i64, i64)]) {
    let order = monotonic_upload_order(completed);
    for (timestamp, is_end, index) in order {
        if is_end {
            completed[index].0.upload_timestamp_end(timestamp);
        } else {
            completed[index].0.upload_timestamp_start(timestamp);
        }
    }
}

fn monotonic_upload_order(completed: &[(TracyGpuSpan, i64, i64)]) -> Vec<(i64, bool, usize)> {
    let mut events = Vec::with_capacity(completed.len() * 2);
    for (index, (_, start_ts, end_ts)) in completed.iter().enumerate() {
        events.push((*start_ts, false, index));
        events.push((*end_ts, true, index));
    }
    events.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| if a.1 { b.2.cmp(&a.2) } else { a.2.cmp(&b.2) })
    });
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tracy_gpu_context_and_monotonic_upload_order() {
        let context = TracyGpuContext::new_vulkan("VulkanGraphics", 1000, 1.0);
        let mut outer = context.begin_span("FrameTotal");
        let mut inner = context.begin_span("MeshDraw");
        inner.end_zone();
        outer.end_zone();

        let completed = vec![(outer, 100, 500), (inner, 200, 400)];
        let order = monotonic_upload_order(&completed);
        assert_eq!(
            order,
            vec![
                (100, false, 0),
                (200, false, 1),
                (400, true, 1),
                (500, true, 0),
            ]
        );
        upload_monotonic_gpu_spans(&completed);
    }
}
