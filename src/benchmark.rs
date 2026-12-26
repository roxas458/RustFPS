//! A bounded, timed benchmark independent from the rolling UI history.
use crate::{
    capture::Backend,
    metrics::{FrameSample, FrameStats},
};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Write},
    path::Path,
    time::{Duration, Instant},
};

pub const MAX_SAMPLES: usize = 1_000_000;

#[derive(Debug)]
pub struct ResultSummary {
    pub count: usize,
    pub elapsed: Duration,
    pub average: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub low1: Option<f64>,
    pub low01: Option<f64>,
    pub complete: bool,
    pub reason: String,
    pub path: String,
}

pub struct Benchmark {
    start: Instant,
    duration: Duration,
    stats: FrameStats,
    writer: BufWriter<File>,
    path: String,
    metric: &'static str,
    gap: bool,
    pid: u32,
    skip_first: bool,
}
impl Benchmark {
    pub fn start(path: &Path, duration: Duration, backend: Backend, pid: u32) -> io::Result<Self> {
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        let mut writer = BufWriter::with_capacity(64 * 1024, file);
        writeln!(writer, "sample,elapsed_ms,pid,metric,frametime_ms,fps")?;
        Ok(Self {
            start: Instant::now(),
            duration,
            stats: FrameStats::new(MAX_SAMPLES),
            writer,
            path: path.display().to_string(),
            metric: backend.key(),
            gap: false,
            pid,
            skip_first: true,
        })
    }
    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }
    pub fn progress(&self) -> f32 {
        (self.elapsed().as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
    }
    pub fn done(&self) -> bool {
        self.elapsed() >= self.duration || self.stats.len() >= MAX_SAMPLES
    }
    pub fn mark_gap(&mut self) {
        self.gap = true;
    }
    pub fn record(&mut self, sample: FrameSample) -> io::Result<()> {
        if self.done() || FrameSample::from_display_interval(sample.frametime_ms).is_none() {
            return Ok(());
        }
        // An interval can have started before the benchmark boundary.
        if self.skip_first {
            self.skip_first = false;
            return Ok(());
        }
        let pid = self.pid;
        let index = self.stats.len() + 1;
        writeln!(
            self.writer,
            "{index},{:.3},{pid},{},{:.6},{:.6}",
            self.elapsed().as_secs_f64() * 1000.0,
            self.metric,
            sample.frametime_ms,
            sample.fps()
        )?;
        self.stats.push(sample);
        Ok(())
    }
    pub fn finish(mut self, natural: bool, reason: impl Into<String>) -> io::Result<ResultSummary> {
        self.writer.flush()?;
        let complete = natural
            && !self.gap
            && !self.stats.is_empty()
            && self.elapsed() >= self.duration
            && self.stats.len() < MAX_SAMPLES;
        let reason = reason.into();
        let count = self.stats.len();
        Ok(ResultSummary {
            count,
            elapsed: self.elapsed(),
            average: self.stats.average_fps(),
            min: self.stats.min_fps(),
            max: self.stats.max_fps(),
            low1: self.stats.low_fps(0.01),
            low01: self.stats.low_fps(0.001),
            complete,
            reason: if self.gap {
                format!("{reason}; capture data lost")
            } else {
                reason
            },
            path: self.path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_session_csv_and_partial_summary() {
        let path =
            std::env::temp_dir().join(format!("rustfps-benchmark-test-{}.csv", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut b = Benchmark::start(
            &path,
            Duration::from_secs(30),
            Backend::NativeApplication,
            42,
        )
        .unwrap();
        assert!(Benchmark::start(
            &path,
            Duration::from_secs(30),
            Backend::NativeApplication,
            42
        )
        .is_err());
        for ms in [99.0, 10.0, 20.0, 30.0] {
            b.record(FrameSample::from_display_interval(ms).unwrap())
                .unwrap();
        }
        b.mark_gap();
        let s = b.finish(false, "stopped").unwrap();
        assert_eq!(s.count, 3);
        assert_eq!(s.average, Some(50.0));
        assert!(!s.complete);
        let csv = std::fs::read_to_string(&path).unwrap();
        assert_eq!(csv.lines().count(), 4);
        assert!(csv.contains(",42,application,"));
        std::fs::remove_file(path).unwrap();
    }
}
