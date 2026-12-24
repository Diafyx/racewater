//! The environment layer: the real clock, the manual clock and the seeded
//! generator.

// A failure in a test is a panic.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use racewater_runtime::{Clock, Environment, ManualClock, Random, SeededRandom, SystemClock};

#[test]
fn the_system_clock_reads_the_time_and_waits() {
    // 2026-01-01 00:00:00 UTC.
    assert!(SystemClock.now_millis() > 1_767_225_600_000);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(SystemClock.sleep(Duration::from_millis(1)));
    assert!(Environment::system().clock().now_millis() > 1_767_225_600_000);
}

#[test]
fn a_manual_clock_moves_only_when_told() {
    let clock = ManualClock::new(1_000);
    assert_eq!(clock.now_millis(), 1_000);
    clock.advance(Duration::from_millis(500));
    assert_eq!(clock.now_millis(), 1_500);
    // A sleep returns at once and moves the clock by its duration.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(clock.sleep(Duration::from_secs(2)));
    assert_eq!(clock.now_millis(), 3_500);
    assert_eq!(ManualClock::default().now_millis(), 0);
}

#[test]
fn a_seed_fixes_the_random_values() {
    // The first SplitMix64 values for seed 0.
    let random = SeededRandom::new(0);
    assert_eq!(random.next_u64(), 0xE220_A839_7B1D_CDAF);
    assert_eq!(random.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    let a = SeededRandom::new(99);
    let b = SeededRandom::new(99);
    for _ in 0..10 {
        assert_eq!(a.next_u64(), b.next_u64());
    }
    // Two generators from entropy are not checked for any value; they only
    // have to work.
    let _ = SeededRandom::from_entropy().next_u64();
    let env = Environment::system();
    let _ = env.random().next_u64();
}

#[test]
fn an_environment_shares_its_clock_and_generator_with_its_clones() {
    let clock = Arc::new(ManualClock::new(0));
    let env = Environment::new(clock.clone(), Arc::new(SeededRandom::new(1)));
    let copy = env.clone();
    clock.advance(Duration::from_secs(1));
    assert_eq!(copy.clock().now_millis(), 1_000);
    let first = env.random().next_u64();
    assert_ne!(copy.random().next_u64(), first);
    assert_eq!(SeededRandom::new(1).next_u64(), first);
}
