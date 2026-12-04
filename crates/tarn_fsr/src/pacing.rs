//! Presentation pacing measurements, for validating frame generation.
//!
//! Frame generation is only worth having if the frames it adds reach the
//! display at an even pace: a generated frame shown 2 ms after a rendered
//! one and 14 ms before the next looks no smoother than no generated frame
//! at all. [`PacingLog`] measures two things over a run:
//!
//! - *Present intervals*: the time between successive returns from the
//!   application's present call, measured on the CPU (with
//!   `QueryPerformanceCounter`, through [`Instant`]). This is the pace the
//!   application produces frames at, which frame generation then doubles.
//! - *Display intervals*: the time between successive frames reaching the
//!   display, from DXGI's frame statistics (`GetFrameStatistics`), which
//!   count every present on the real swapchain, generated frames included.
//!   A thread polls them every half millisecond, so that each present is
//!   seen on its own even at twice the rendered frame rate.
//!
//! [`PacingLog::finish`] summarizes both as a [`PacingReport`].

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tarn_rhi::Swapchain;
use windows::Win32::Graphics::Dxgi::{DXGI_FRAME_STATISTICS, IDXGISwapChain4};
use windows::Win32::System::Performance::QueryPerformanceFrequency;
use windows::core::Interface;

/// How often the sampling thread reads the frame statistics.
const POLL_INTERVAL: Duration = Duration::from_micros(500);

/// An interval longer than this many times the mean counts as a stutter.
///
/// The mean rather than the median, because with vertical sync the display
/// intervals are whole numbers of refreshes: at 218 frames per second on a
/// 360 Hz display, frames alternate between one refresh and two, so the
/// median is one refresh and every second frame would count as a stutter.
pub const STUTTER_FACTOR: f64 = 1.5;

/// One reading of the frame statistics that showed a new present.
#[derive(Clone, Copy, Debug)]
struct Sample {
    /// `PresentCount`: which present was the latest to reach the display.
    present: u32,
    /// `SyncRefreshCount`: the vertical blank it was shown at.
    refresh: u32,
    /// `SyncQPCTime`: when that vertical blank happened, in
    /// `QueryPerformanceCounter` ticks.
    qpc: i64,
}

/// What the sampling thread hands back.
#[derive(Default)]
struct Samples {
    samples: Vec<Sample>,
    /// How many readings failed, and the last error.
    failures: u64,
    last_error: Option<String>,
}

/// The thread that polls the frame statistics.
struct Sampler {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Samples>,
}

impl Sampler {
    fn start(swapchain: IDXGISwapChain4) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let mut out = Samples::default();
            let mut last = None;
            while !stopped.load(Ordering::Relaxed) {
                let mut stats = DXGI_FRAME_STATISTICS::default();
                // SAFETY: a plain query on a live swapchain (this thread
                // holds a reference to it) into a local structure; DXGI
                // swapchains may be used from several threads.
                match unsafe { swapchain.GetFrameStatistics(&raw mut stats) } {
                    Ok(()) if last != Some(stats.PresentCount) => {
                        last = Some(stats.PresentCount);
                        out.samples.push(Sample {
                            present: stats.PresentCount,
                            refresh: stats.SyncRefreshCount,
                            qpc: stats.SyncQPCTime,
                        });
                    }
                    Ok(()) => {}
                    Err(error) => {
                        out.failures += 1;
                        out.last_error = Some(error.message());
                    }
                }
                thread::sleep(POLL_INTERVAL);
            }
            out
        });
        Self { stop, thread }
    }

    fn finish(self) -> Samples {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().unwrap_or_default()
    }
}

/// Records presentation pacing over a run (what it measures is described at
/// the top of `crates/tarn_fsr/src/pacing.rs`).
///
/// Create it once the run has settled (after loading and the first frames,
/// whose hitches would otherwise dominate), call
/// [`presented`](Self::presented) after every present, and
/// [`finish`](Self::finish) before the swapchain is destroyed.
pub struct PacingLog {
    /// Milliseconds between successive returns from present.
    intervals: Vec<f64>,
    /// Milliseconds spent inside each present call.
    blocked: Vec<f64>,
    last_return: Option<Instant>,
    sampler: Option<Sampler>,
}

impl PacingLog {
    /// Starts measuring presents to `swapchain` (a plain or a
    /// frame-generation swapchain).
    pub fn new(swapchain: &Swapchain) -> Self {
        let raw = swapchain.raw();
        // SAFETY: `raw` is the swapchain's live `IDXGISwapChain4*`; cloning
        // the borrowed interface takes a reference of its own.
        let sampler =
            unsafe { IDXGISwapChain4::from_raw_borrowed(&raw) }.cloned().map(Sampler::start);
        Self { intervals: Vec::new(), blocked: Vec::new(), last_return: None, sampler }
    }

    /// Records a present: call right after it returned, with the time the
    /// call started.
    pub fn presented(&mut self, call_started: Instant) {
        let now = Instant::now();
        self.blocked.push(milliseconds(now - call_started));
        if let Some(last) = self.last_return {
            self.intervals.push(milliseconds(now - last));
        }
        self.last_return = Some(now);
    }

    /// Stops measuring and summarizes the run. Call before the swapchain is
    /// destroyed: the sampling thread holds a reference to it until then.
    pub fn finish(mut self) -> PacingReport {
        let samples = self.sampler.take().map(Sampler::finish).unwrap_or_default();
        let mut frequency = 0;
        // SAFETY: writes the counter frequency into a local.
        let frequency = match unsafe { QueryPerformanceFrequency(&raw mut frequency) } {
            Ok(()) if frequency > 0 => frequency as f64,
            _ => 10_000_000.0, // What every current version of Windows uses.
        };
        let mut display = Vec::new();
        let mut refreshes = [0; 4];
        let mut unresolved = 0;
        let mut refresh_periods = Vec::new();
        for pair in samples.samples.windows(2) {
            let (before, after) = (pair[0], pair[1]);
            let milliseconds = (after.qpc - before.qpc) as f64 * 1000.0 / frequency;
            let shown_for = after.refresh.wrapping_sub(before.refresh);
            if (1..1000).contains(&shown_for) {
                refresh_periods.push(milliseconds / f64::from(shown_for));
            }
            match after.present.wrapping_sub(before.present) {
                1 => {
                    display.push(milliseconds);
                    refreshes[(shown_for as usize).min(3)] += 1;
                }
                // Several presents between two readings (or a counter that
                // went backwards after the swapchain was reset).
                missed if missed < 1000 => unresolved += missed as usize - 1,
                _ => {}
            }
        }
        PacingReport {
            presents: IntervalStats::from_milliseconds(&self.intervals),
            present_call: IntervalStats::from_milliseconds(&self.blocked),
            display: IntervalStats::from_milliseconds(&display),
            refresh_period: IntervalStats::from_milliseconds(&refresh_periods)
                .map(|stats| stats.p50),
            refreshes,
            unresolved,
            statistics_failures: samples.failures,
            statistics_error: samples.last_error,
        }
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// A summary of a series of intervals, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IntervalStats {
    /// How many intervals there were.
    pub count: usize,
    /// Their mean.
    pub mean: f64,
    /// The median.
    pub p50: f64,
    /// The 95th percentile: 5 % of the intervals were longer.
    pub p95: f64,
    /// The 99th percentile.
    pub p99: f64,
    /// The longest.
    pub max: f64,
    /// How many were longer than [`STUTTER_FACTOR`] times the mean.
    pub stutters: usize,
}

impl IntervalStats {
    /// Summarizes `values` (milliseconds); `None` if there are none.
    pub fn from_milliseconds(values: &[f64]) -> Option<Self> {
        if values.is_empty() {
            return None;
        }
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        // Nearest-rank percentiles.
        let percentile = |p: f64| {
            let rank = (p * sorted.len() as f64).ceil() as usize;
            sorted[rank.clamp(1, sorted.len()) - 1]
        };
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        Some(Self {
            count: values.len(),
            mean,
            p50: percentile(0.5),
            p95: percentile(0.95),
            p99: percentile(0.99),
            max: sorted[sorted.len() - 1],
            stutters: values.iter().filter(|&&value| value > STUTTER_FACTOR * mean).count(),
        })
    }
}

impl fmt::Display for IntervalStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} intervals, mean {:.2} ms ({:.1} Hz), p50 {:.2}, p95 {:.2}, p99 {:.2}, max {:.2}, \
             {} stutters (> {STUTTER_FACTOR}x mean)",
            self.count,
            self.mean,
            1000.0 / self.mean.max(1e-6),
            self.p50,
            self.p95,
            self.p99,
            self.max,
            self.stutters,
        )
    }
}

/// What a [`PacingLog`] measured.
#[derive(Clone, Debug)]
pub struct PacingReport {
    /// Time between successive returns from the application's present call.
    pub presents: Option<IntervalStats>,
    /// Time spent inside each present call (blocked by the swapchain).
    pub present_call: Option<IntervalStats>,
    /// Time between successive frames reaching the display, generated
    /// frames included; `None` when DXGI gave no frame statistics.
    pub display: Option<IntervalStats>,
    /// The display's refresh period in milliseconds, estimated from the
    /// frame statistics.
    pub refresh_period: Option<f64>,
    /// How many displayed frames stayed on screen for zero (replaced within
    /// the same refresh, which happens only without vertical sync), one, two,
    /// and three or more refreshes.
    pub refreshes: [usize; 4],
    /// Displayed frames whose interval could not be measured because more
    /// than one present happened between two readings.
    pub unresolved: usize,
    /// How many readings of the frame statistics failed.
    pub statistics_failures: u64,
    /// The last reason a reading failed.
    pub statistics_error: Option<String>,
}

impl fmt::Display for PacingReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let line = |stats: &Option<IntervalStats>| {
            stats.map_or_else(|| "no data".to_string(), |stats| stats.to_string())
        };
        writeln!(f, "present to present (CPU): {}", line(&self.presents))?;
        writeln!(f, "time inside present (CPU): {}", line(&self.present_call))?;
        writeln!(f, "display to display (DXGI): {}", line(&self.display))?;
        if let Some(period) = self.refresh_period {
            write!(f, "refresh period {period:.2} ms ({:.1} Hz); ", 1000.0 / period.max(1e-6))?;
        }
        let [zero, one, two, more] = self.refreshes;
        write!(
            f,
            "refreshes per displayed frame: 0: {zero}, 1: {one}, 2: {two}, 3+: {more}; \
             {} unresolved",
            self.unresolved
        )?;
        if self.statistics_failures > 0 {
            write!(
                f,
                "; {} failed readings of the frame statistics ({})",
                self.statistics_failures,
                self.statistics_error.as_deref().unwrap_or("no reason given")
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_and_stutters() {
        let mut values = vec![10.0; 98];
        values.extend([20.0, 30.0]);
        let stats = IntervalStats::from_milliseconds(&values).unwrap();
        assert_eq!(stats.count, 100);
        assert_eq!(stats.p50, 10.0);
        assert_eq!(stats.p95, 10.0);
        assert_eq!(stats.p99, 20.0);
        assert_eq!(stats.max, 30.0);
        assert_eq!(stats.stutters, 2);
        assert!((stats.mean - 10.3).abs() < 1e-9);
        assert_eq!(IntervalStats::from_milliseconds(&[]), None);
    }
}
