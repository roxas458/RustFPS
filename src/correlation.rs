//! Correlates confirmed display observations, not Present API calls.
use std::collections::HashMap;
use crate::metrics::FrameSample;

pub struct Correlator {
    pid: u32,
    frequency: u64,
    last: HashMap<u64, u64>,
}

impl Correlator {
    pub fn new(pid: u32, frequency: u64) -> Self {
        Self { pid, frequency, last: HashMap::new() }
    }

    pub fn reset(&mut self) {
        self.last.clear();
    }

    pub fn displayed(&mut self, pid: u32, swapchain: u64, ticks: u64) -> Option<FrameSample> {
        if pid != self.pid || self.frequency == 0 {
            return None;
        }
        if !self.last.contains_key(&swapchain) && self.last.len() >= 256 {
            self.last.clear();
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
}
