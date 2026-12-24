use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSample {
    pub frametime_ms: f64,
}

impl FrameSample {
    pub fn from_display_interval(ms: f64) -> Option<Self> {
        (ms.is_finite() && ms > 0.0 && ms < 10_000.0).then_some(Self { frametime_ms: ms })
    }

    pub fn fps(self) -> f64 {
        1000.0 / self.frametime_ms
    }
}

#[derive(Default, Debug)]
pub struct FrameStats {
    samples: VecDeque<FrameSample>,
    capacity: usize,
}

impl FrameStats {
    pub fn new(capacity: usize) -> Self {
        Self {
            samples: VecDeque::new(),
            capacity,
        }
    }

    pub fn push(&mut self, sample: FrameSample) {
        if self.capacity == 0 {
            return;
        }
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
    pub fn recent(&self) -> impl Iterator<Item = f64> + '_ {
        self.samples.iter().map(|s| s.fps())
    }
    pub fn latest_frametime(&self) -> Option<f64> {
        self.samples.back().map(|s| s.frametime_ms)
    }
    /// Average FPS = total frames divided by total display interval.
    pub fn average_fps(&self) -> Option<f64> {
        (!self.samples.is_empty()).then(|| {
            1000.0 * self.samples.len() as f64
                / self.samples.iter().map(|s| s.frametime_ms).sum::<f64>()
        })
    }
    pub fn min_fps(&self) -> Option<f64> {
        self.recent().reduce(f64::min)
    }
    pub fn max_fps(&self) -> Option<f64> {
        self.recent().reduce(f64::max)
    }
    pub fn latest_fps(&self) -> Option<f64> {
        self.samples.back().map(|s| s.fps())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_fake_or_invalid_intervals() {
        for ms in [0.0, -1.0, f64::NAN, f64::INFINITY, 10_000.0] {
            assert!(FrameSample::from_display_interval(ms).is_none());
        }
    }
    #[test]
    fn computes_time_weighted_fps() {
        let mut stats = FrameStats::new(2);
        stats.push(FrameSample::from_display_interval(10.0).unwrap());
        stats.push(FrameSample::from_display_interval(20.0).unwrap());
        assert!((stats.average_fps().unwrap() - 66.6666667).abs() < 0.0001);
        assert_eq!(stats.min_fps(), Some(50.0));
        assert_eq!(stats.max_fps(), Some(100.0));
        stats.push(FrameSample::from_display_interval(25.0).unwrap());
        assert_eq!(stats.len(), 2);
    }
}
