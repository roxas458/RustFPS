use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSample {
    pub frametime_ms: f64,
}

impl FrameSample {
    pub fn from_display_interval(ms: f64) -> Option<Self> {
        (ms.is_finite() && ms > 0.0 && ms < 10_000.0 && (1000.0 / ms).is_finite())
            .then_some(Self { frametime_ms: ms })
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
        if self.capacity == 0 || FrameSample::from_display_interval(sample.frametime_ms).is_none() {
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
    pub fn frametimes(&self) -> impl Iterator<Item = f64> + '_ {
        self.samples.iter().map(|s| s.frametime_ms)
    }

    /// Mean FPS of the slowest fraction of the rolling sample window.
    pub fn low_fps(&self, fraction: f64) -> Option<f64> {
        if self.is_empty() || !fraction.is_finite() || fraction <= 0.0 || fraction > 1.0 {
            return None;
        }
        let mut times: Vec<_> = self.frametimes().collect();
        times.sort_by(|a, b| b.total_cmp(a));
        let count = ((times.len() as f64 * fraction).ceil() as usize).max(1);
        Some(1000.0 * count as f64 / times[..count].iter().sum::<f64>())
    }

    pub fn export_csv(&self, mut writer: impl std::io::Write) -> std::io::Result<()> {
        writeln!(writer, "sample,frametime_ms,fps")?;
        for (index, sample) in self.samples.iter().enumerate() {
            writeln!(
                writer,
                "{},{:.6},{:.6}",
                index + 1,
                sample.frametime_ms,
                sample.fps()
            )?;
        }
        Ok(())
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
    fn slow_frames_and_csv() {
        let mut stats = FrameStats::new(100);
        for ms in [10.0, 20.0, 40.0, 80.0] {
            stats.push(FrameSample::from_display_interval(ms).unwrap());
        }
        assert_eq!(stats.low_fps(0.01), Some(12.5));
        assert!((stats.low_fps(0.5).unwrap() - 1000.0 / 60.0).abs() < 0.0001);
        let mut csv = Vec::new();
        stats.export_csv(&mut csv).unwrap();
        assert_eq!(String::from_utf8(csv).unwrap().lines().count(), 5);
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
