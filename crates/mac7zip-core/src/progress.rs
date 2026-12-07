use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::{CoreError, Result};

/// Cooperative cancellation token shared across threads and FFI boundaries.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        Ok(())
    }
}

/// Callback sink receiving normalized progress (`0.0..=1.0`) and optional item name.
pub trait ProgressReporter: Send + Sync {
    fn report(&self, fraction: f64, current_item: Option<&str>);
}

/// No-op progress reporter for callers that do not observe progress.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopProgress;

impl ProgressReporter for NoopProgress {
    fn report(&self, _fraction: f64, _current_item: Option<&str>) {}
}

/// Coalesces progress callbacks so streaming I/O never floods UI observers.
pub(crate) struct ThrottledProgress<'a> {
    sink: &'a dyn ProgressReporter,
    min_interval: Duration,
    last_emit: Option<Instant>,
    last_fraction: f64,
}

impl<'a> ThrottledProgress<'a> {
    pub(crate) fn new(sink: &'a dyn ProgressReporter) -> Self {
        Self {
            sink,
            min_interval: Duration::from_millis(100),
            last_emit: None,
            last_fraction: -1.0,
        }
    }

    pub(crate) fn update(&mut self, fraction: f64, current_item: Option<&str>) {
        let clamped = fraction.clamp(0.0, 1.0);
        let now = Instant::now();
        let should_emit = match self.last_emit {
            None => true,
            Some(prev) => {
                clamped >= 1.0
                    || now.duration_since(prev) >= self.min_interval
                    || (clamped - self.last_fraction).abs() >= 0.05
            }
        };
        if should_emit {
            self.last_emit = Some(now);
            self.last_fraction = clamped;
            self.sink.report(clamped, current_item);
        }
    }

    pub(crate) fn finish(&mut self) {
        self.last_emit = Some(Instant::now());
        self.last_fraction = 1.0;
        self.sink.report(1.0, None);
    }
}
