use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(super) struct SaveScheduler {
    first_frame: Option<Instant>,
    last_start: Option<Instant>,
    outstanding: usize,
    follow_up: bool,
}

impl SaveScheduler {
    pub(super) fn mark_frame(&mut self, now: Instant) {
        self.first_frame.get_or_insert(now);
    }

    pub(super) fn started(&self) -> bool {
        self.first_frame.is_some()
    }

    pub(super) fn in_flight(&self) -> bool {
        self.outstanding > 0
    }

    pub(super) fn request_manual(&mut self) -> bool {
        if self.in_flight() {
            self.follow_up = true;
            return false;
        }
        self.started()
    }

    pub(super) fn automatic_due(&self, now: Instant, autosave_minutes: u32) -> bool {
        let Some(reference) = self.last_start.or(self.first_frame) else {
            return false;
        };
        autosave_minutes > 0
            && !self.in_flight()
            && now.saturating_duration_since(reference)
                >= Duration::from_secs(u64::from(autosave_minutes) * 60)
    }

    pub(super) fn begin(&mut self, now: Instant) {
        self.outstanding += 1;
        self.last_start = Some(now);
        self.follow_up = false;
    }

    pub(super) fn finish(&mut self) -> bool {
        self.outstanding = self.outstanding.saturating_sub(1);
        !self.in_flight() && std::mem::take(&mut self.follow_up)
    }

    pub(super) fn session_seconds(&self, now: Instant) -> u64 {
        self.first_frame.map_or(0, |first_frame| {
            now.saturating_duration_since(first_frame).as_secs()
        })
    }
}
