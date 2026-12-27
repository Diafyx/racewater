//! The one layer through which a job reaches time and randomness.
//!
//! ADR 0005: no operator or connector reads the clock, waits or picks a
//! random value directly. They ask the [`Environment`] of the job, so a
//! test or a simulator can pass a [`ManualClock`] and a [`SeededRandom`]
//! and every run repeats exactly. Clippy's `disallowed_methods` and
//! `disallowed_types` (in `clippy.toml`) reject the direct calls everywhere
//! else; this module is the only place that allows them.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

/// A future that a trait object can return: boxed, and `Send` so that a
/// task can hold it across an `await`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The time of a job.
pub trait Clock: Send + Sync {
    /// The current time, in milliseconds since 1970-01-01 00:00:00 UTC.
    fn now_millis(&self) -> i64;

    /// Waits for `duration`.
    fn sleep(&self, duration: Duration) -> BoxFuture<'static, ()>;
}

/// Random values for a job.
pub trait Random: Send + Sync {
    /// The next random value, uniform over every `u64`.
    fn next_u64(&self) -> u64;
}

/// The real clock of the machine. The future of its `sleep` must run in a
/// tokio runtime with time enabled, as [`Job::run_blocking`](crate::Job::run_blocking)
/// builds.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

// The one place that reads the real clock and waits in real time.
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
impl Clock for SystemClock {
    fn now_millis(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'static, ()> {
        // The timer is made on the first poll, inside the runtime, so the
        // future can be made outside it.
        Box::pin(async move { tokio::time::sleep(duration).await })
    }
}

/// A clock that moves only when told to: by [`ManualClock::advance`], or
/// by the duration of each `sleep`, which returns at once. Two runs with
/// the same calls see the same times.
#[derive(Debug, Default)]
pub struct ManualClock {
    millis: AtomicI64,
}

impl ManualClock {
    /// A clock that reads `millis` milliseconds since 1970.
    #[must_use]
    pub fn new(millis: i64) -> Self {
        Self {
            millis: AtomicI64::new(millis),
        }
    }

    /// Moves the clock forward by `duration`.
    pub fn advance(&self, duration: Duration) {
        let millis = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
        self.millis.fetch_add(millis, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_millis(&self) -> i64 {
        self.millis.load(Ordering::SeqCst)
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'static, ()> {
        self.advance(duration);
        Box::pin(std::future::ready(()))
    }
}

/// Random values from a seed (the `SplitMix64` generator): the same seed
/// gives the same values in the same order.
#[derive(Debug, Default)]
pub struct SeededRandom {
    state: AtomicU64,
}

impl SeededRandom {
    /// A generator that starts from `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            state: AtomicU64::new(seed),
        }
    }

    /// A generator with a seed that differs from run to run, taken from the
    /// random keys the standard library gives each hash map.
    #[must_use]
    #[allow(clippy::disallowed_methods, clippy::disallowed_types)]
    pub fn from_entropy() -> Self {
        use std::hash::BuildHasher;
        Self::new(std::collections::hash_map::RandomState::new().hash_one(0_u8))
    }
}

impl Random for SeededRandom {
    fn next_u64(&self) -> u64 {
        const STEP: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut z = self
            .state
            .fetch_add(STEP, Ordering::SeqCst)
            .wrapping_add(STEP);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// The time and randomness a job, its operators and its connectors use.
/// Cloning it is cheap, and the clones share the clock and the generator.
#[derive(Clone)]
pub struct Environment {
    clock: Arc<dyn Clock>,
    random: Arc<dyn Random>,
}

impl Environment {
    /// An environment with `clock` and `random`.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>, random: Arc<dyn Random>) -> Self {
        Self { clock, random }
    }

    /// The real clock and a generator seeded differently in each run.
    #[must_use]
    pub fn system() -> Self {
        Self::new(
            Arc::new(SystemClock),
            Arc::new(SeededRandom::from_entropy()),
        )
    }

    /// The clock.
    #[must_use]
    pub fn clock(&self) -> &dyn Clock {
        self.clock.as_ref()
    }

    /// The random generator.
    #[must_use]
    pub fn random(&self) -> &dyn Random {
        self.random.as_ref()
    }
}
