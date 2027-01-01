use rustfps::metrics::{FrameSample, FrameStats};

#[test]
fn rolling_real_intervals_yield_expected_stats() {
    let events = [16.0, 20.0, 25.0];
    let mut stats = FrameStats::new(3);
    for duration in events {
        stats.push(FrameSample::from_display_interval(duration).unwrap());
    }
    assert_eq!(stats.len(), 3);
    assert!((stats.average_fps().unwrap() - (3000.0 / 61.0)).abs() < 0.0001);
    assert!((stats.latest_fps().unwrap() - 40.0).abs() < 1e-8);
}
