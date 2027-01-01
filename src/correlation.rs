//! Correlation of runtime Present calls and a conservative subset of hardware flips.
use crate::metrics::FrameSample;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Api {
    Dxgi,
    D3d9,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Application,
    DirectFlip,
}

type Chain = (Api, u64);
type Thread = (Api, u32);

#[derive(Clone, Copy)]
struct Pending {
    chain: Chain,
    start: u64,
    flip: bool,
    sequence: Option<u32>,
}

#[derive(Clone, Copy)]
struct Submission {
    present: Pending,
    success: bool,
    screen: Option<u64>,
}

/// Validates intervals for one stream at a time; the first observed stream is
/// selected until reset. Never merges simultaneous swapchains into one FPS value.
struct Intervals {
    frequency: u64,
    last: Option<(Chain, u64)>,
}

impl Intervals {
    fn observe(&mut self, chain: Chain, ticks: u64) -> Option<FrameSample> {
        if self.frequency == 0 {
            return None;
        }
        let Some((active, previous)) = self.last else {
            self.last = Some((chain, ticks));
            return None;
        };
        if active != chain || ticks <= previous {
            return None;
        }
        self.last = Some((chain, ticks));
        FrameSample::from_display_interval(
            (ticks - previous) as f64 * 1000.0 / self.frequency as f64,
        )
    }
}

pub struct RuntimeCorrelator {
    pid: u32,
    mode: Mode,
    intervals: Intervals,
    pending: HashMap<Thread, Pending>,
    submissions: HashMap<u32, Submission>,
    overflow: bool,
}

impl RuntimeCorrelator {
    pub fn new(pid: u32, frequency: u64, mode: Mode) -> Self {
        Self {
            pid,
            mode,
            intervals: Intervals {
                frequency,
                last: None,
            },
            pending: HashMap::new(),
            submissions: HashMap::new(),
            overflow: false,
        }
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        self.submissions.clear();
        self.intervals.last = None;
    }

    pub fn start(&mut self, pid: u32, tid: u32, api: Api, chain: u64, flags: u32, ticks: u64) {
        if pid != self.pid {
            return;
        }
        // Retire incomplete associations before they exhaust the bounded maps.
        let max_age = self.intervals.frequency.saturating_mul(2);
        self.pending
            .retain(|_, p| ticks.saturating_sub(p.start) <= max_age);
        self.submissions
            .retain(|_, s| ticks.saturating_sub(s.present.start) <= max_age);
        if self.pending.len() >= 256 || self.submissions.len() >= 2048 {
            self.reset();
            self.overflow = true;
        }
        if let Some(old) = self.pending.remove(&(api, tid)) {
            if let Some(seq) = old.sequence {
                if self
                    .submissions
                    .get(&seq)
                    .is_some_and(|s| s.present.start == old.start && s.present.chain == old.chain)
                {
                    self.submissions.remove(&seq);
                }
            }
        }
        // DXGI TEST and DO_NOT_SEQUENCE; D3D9 DONOTFLIP. Skip test-only calls.
        let ignored = match api {
            Api::Dxgi => flags & 3 != 0,
            Api::D3d9 => flags & 4 != 0,
        };
        if !ignored && chain != 0 {
            self.pending.insert(
                (api, tid),
                Pending {
                    chain: (api, chain),
                    start: ticks,
                    flip: false,
                    sequence: None,
                },
            );
        }
    }

    pub fn stop(
        &mut self,
        pid: u32,
        tid: u32,
        api: Api,
        result: u32,
        ticks: u64,
    ) -> Option<FrameSample> {
        if pid != self.pid {
            return None;
        }
        let pending = self.pending.remove(&(api, tid))?;
        // Only S_OK; excludes occluded, mode-change and failed statuses.
        let success = result == 0 && ticks >= pending.start;
        if self.mode == Mode::Application {
            return if success {
                self.intervals.observe(pending.chain, pending.start)
            } else {
                None
            };
        }
        let sequence = pending.sequence?;
        let submission = self.submissions.get_mut(&sequence)?;
        if submission.present.start != pending.start || submission.present.chain != pending.chain {
            return None;
        }
        if !success {
            self.submissions.remove(&sequence);
            return None;
        }
        submission.success = true;
        self.complete(sequence)
    }

    pub fn take_overflow(&mut self) -> bool {
        std::mem::take(&mut self.overflow)
    }

    fn matching_thread(&self, tid: u32) -> Option<Thread> {
        match (
            self.pending.contains_key(&(Api::Dxgi, tid)),
            self.pending.contains_key(&(Api::D3d9, tid)),
        ) {
            (true, false) => Some((Api::Dxgi, tid)),
            (false, true) => Some((Api::D3d9, tid)),
            _ => None,
        }
    }

    pub fn flip(&mut self, pid: u32, tid: u32, mmio: bool) {
        if self.mode == Mode::DirectFlip && pid == self.pid {
            if let Some(key) = self.matching_thread(tid) {
                if let Some(p) = self.pending.get_mut(&key) {
                    p.flip = mmio;
                }
            }
        }
    }

    /// Composed/MPO paths are intentionally excluded from this backend.
    pub fn composed(&mut self, pid: u32, tid: u32) {
        if pid != self.pid {
            return;
        }
        if let Some(key) = self.matching_thread(tid) {
            if let Some(p) = self.pending.get_mut(&key) {
                p.flip = false;
                if let Some(seq) = p.sequence.take() {
                    self.submissions.remove(&seq);
                }
            }
        }
    }

    pub fn submit(&mut self, pid: u32, tid: u32, seq: u32, present_packet: bool, ticks: u64) {
        if self.mode != Mode::DirectFlip || seq == 0 {
            return;
        }
        // Any reuse of a sequence while pending is ambiguous (including other PIDs).
        if self.submissions.remove(&seq).is_some() {
            return;
        }
        if pid != self.pid || !present_packet {
            return;
        }
        let Some(key) = self.matching_thread(tid) else {
            return;
        };
        let Some(p) = self.pending.get_mut(&key) else {
            return;
        };
        if !p.flip || p.sequence.is_some() || ticks < p.start {
            return;
        }
        p.sequence = Some(seq);
        self.submissions.insert(
            seq,
            Submission {
                present: *p,
                success: false,
                screen: None,
            },
        );
    }

    pub fn screen(&mut self, seq: u32, ticks: u64) -> Option<FrameSample> {
        let p = self.submissions.get_mut(&seq)?;
        // Expire old associations, never count a stale fence after sequence reuse.
        if ticks < p.present.start
            || ticks - p.present.start > self.intervals.frequency.saturating_mul(2)
        {
            self.submissions.remove(&seq);
            return None;
        }
        if p.screen.is_none() {
            p.screen = Some(ticks);
        }
        self.complete(seq)
    }

    fn complete(&mut self, seq: u32) -> Option<FrameSample> {
        let p = *self.submissions.get(&seq)?;
        let screen = p.screen?;
        if !p.success {
            return None;
        }
        self.submissions.remove(&seq);
        self.intervals.observe(p.present.chain, screen)
    }
}

/// Compatibility utility for already-confirmed observations from a trace.
pub struct Correlator {
    pid: u32,
    frequency: u64,
    last: HashMap<u64, u64>,
}
impl Correlator {
    pub fn new(pid: u32, frequency: u64) -> Self {
        Self {
            pid,
            frequency,
            last: HashMap::new(),
        }
    }
    pub fn reset(&mut self) {
        self.last.clear();
    }
    pub fn displayed(&mut self, pid: u32, swapchain: u64, ticks: u64) -> Option<FrameSample> {
        if pid != self.pid || self.frequency == 0 {
            return None;
        }
        if !self.last.contains_key(&swapchain) && self.last.len() >= 256 {
            self.reset();
        }
        let previous = self.last.entry(swapchain).or_insert(ticks);
        if ticks <= *previous {
            return None;
        }
        let delta = ticks - *previous;
        *previous = ticks;
        FrameSample::from_display_interval(delta as f64 * 1000.0 / self.frequency as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolates_processes_and_swapchains() {
        let mut c = Correlator::new(42, 1000);
        assert!(c.displayed(42, 1, 100).is_none());
        assert!(c.displayed(43, 1, 110).is_none());
        assert!(c.displayed(42, 2, 115).is_none());
        assert!(c.displayed(42, 1, 99).is_none());
        assert_eq!(c.displayed(42, 1, 120).unwrap().frametime_ms, 20.0);
        assert_eq!(c.displayed(42, 2, 125).unwrap().frametime_ms, 10.0);
        c.reset();
        assert!(c.displayed(42, 1, 130).is_none());
    }
    #[test]
    fn application_requires_matching_successful_stop_and_one_stream() {
        let mut c = RuntimeCorrelator::new(7, 1000, Mode::Application);
        c.start(7, 1, Api::Dxgi, 9, 0, 100);
        assert!(c.stop(7, 1, Api::Dxgi, 0, 101).is_none());
        c.start(7, 1, Api::Dxgi, 9, 1, 110);
        assert!(c.stop(7, 1, Api::Dxgi, 0, 111).is_none());
        c.start(7, 1, Api::Dxgi, 9, 0, 115);
        assert!(c.stop(7, 1, Api::Dxgi, 0x887a0001, 116).is_none());
        c.start(7, 2, Api::Dxgi, 10, 0, 119);
        assert!(c.stop(7, 2, Api::Dxgi, 0, 120).is_none());
        c.start(7, 1, Api::Dxgi, 9, 0, 125);
        assert_eq!(c.stop(7, 1, Api::Dxgi, 0, 126).unwrap().frametime_ms, 25.0);
    }
    #[test]
    fn expired_submission_cannot_match_reused_fence() {
        let mut c = RuntimeCorrelator::new(7, 1000, Mode::DirectFlip);
        c.start(7, 1, Api::Dxgi, 9, 0, 100);
        c.flip(7, 1, true);
        c.submit(7, 1, 3, true, 101);
        assert!(c.stop(7, 1, Api::Dxgi, 0, 102).is_none());
        c.start(7, 1, Api::Dxgi, 9, 0, 2200);
        assert!(c.submissions.is_empty());
        assert!(c.screen(3, 2201).is_none());
    }
    #[test]
    fn flip_requires_success_and_screen_fence_even_when_screen_arrives_first() {
        let mut c = RuntimeCorrelator::new(7, 1000, Mode::DirectFlip);
        for (start, seq) in [(100, 1), (120, 2)] {
            c.start(7, 1, Api::Dxgi, 9, 0, start);
            c.flip(7, 1, true);
            c.submit(7, 1, seq, true, start + 1);
            assert!(c.screen(seq, start + 2).is_none());
            let sample = c.stop(7, 1, Api::Dxgi, 0, start + 3);
            if seq == 2 {
                assert_eq!(sample.unwrap().frametime_ms, 20.0);
            } else {
                assert!(sample.is_none());
            }
            assert!(c.screen(seq, start + 4).is_none());
        }
        c.start(7, 1, Api::Dxgi, 9, 0, 150);
        c.flip(7, 1, true);
        c.submit(7, 1, 3, true, 151);
        c.submit(8, 2, 3, true, 152);
        assert!(c.stop(7, 1, Api::Dxgi, 0, 153).is_none());
        assert!(c.screen(3, 154).is_none());
    }
}
