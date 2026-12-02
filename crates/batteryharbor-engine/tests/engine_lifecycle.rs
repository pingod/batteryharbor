//! Ports of `EngineLifecycleTests.swift` and `EngineCadenceTests.swift`.
//!
//! These use the real scan thread, so they wait on wall time instead of a replay clock. The
//! point is the start/stop handoff: `stop()` only sets a flag, and a `start()` in that window
//! must not be lost, because the engine would then sit idle with no error anywhere.

mod replay;

use std::sync::Arc;
use std::time::{Duration, Instant};

use batteryharbor_engine::{BatteryEngine, MemoryPreferenceValues, ReceiverPreferences};
use replay::{ReplayClock, ReplayPowerSources, granted_source, replay_engine};

fn engine() -> Arc<BatteryEngine> {
    replay_engine(
        granted_source(Vec::new),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &ReplayClock::new(),
    )
}

fn wait(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    condition()
}

#[test]
fn an_immediate_restart_after_stop_keeps_scanning() {
    let engine = engine();
    engine.start();
    assert!(
        wait(Duration::from_secs(3), || engine.scan_count() >= 1),
        "first pass"
    );
    engine.stop();
    // Deliberately no wait for is_running() == false: this is the race window.
    engine.start();

    assert!(
        wait(Duration::from_secs(4), || engine.scan_count() >= 2),
        "start() right after stop() must resume scanning"
    );
    assert!(engine.is_running());
    engine.stop();
    let _ = wait(Duration::from_secs(5), || !engine.is_running());
}

#[test]
fn a_repeated_start_never_runs_two_loops() {
    let engine = engine();
    engine.start();
    assert!(wait(Duration::from_secs(3), || engine.scan_count() >= 1));
    engine.stop();
    engine.start();
    engine.start();
    engine.start();
    std::thread::sleep(Duration::from_secs(2));

    assert!(
        engine.scan_count() <= 3,
        "three extra start() calls must not multiply the cadence, saw {}",
        engine.scan_count()
    );
    engine.stop();
    let _ = wait(Duration::from_secs(5), || !engine.is_running());
}

#[test]
fn stop_is_asynchronous_and_eventually_settles() {
    let engine = engine();
    engine.start();
    assert!(wait(Duration::from_secs(3), || engine.is_running()));
    engine.stop();
    assert!(
        wait(Duration::from_secs(5), || !engine.is_running()),
        "stop() must eventually retire the thread"
    );
}

#[test]
fn concurrent_start_stop_leaves_a_working_engine() {
    let engine = engine();
    let mut handles = Vec::new();
    for index in 0..24 {
        let engine = Arc::clone(&engine);
        handles.push(std::thread::spawn(move || {
            if index % 2 == 0 {
                engine.start();
            } else {
                engine.stop();
            }
        }));
    }
    for handle in handles {
        handle.join().expect("a start/stop thread");
    }
    engine.start();
    assert!(
        wait(Duration::from_secs(5), || engine.is_running()),
        "the engine must be usable after the stress"
    );
    let before = engine.scan_count();
    // Enumeration is throttled to once every 10 seconds, and the final start() may have been a
    // no-op because a stress start left the loop running, so force the next pass.
    engine.kick();
    assert!(
        wait(Duration::from_secs(5), || engine.scan_count() > before),
        "and must still scan"
    );
    engine.stop();
    let _ = wait(Duration::from_secs(5), || !engine.is_running());
}

#[test]
fn the_scan_loop_waits_between_passes() {
    let engine = engine();
    engine.start();
    std::thread::sleep(Duration::from_secs(2));
    engine.stop();
    // Let the pass in flight unwind.
    std::thread::sleep(Duration::from_millis(1200));

    assert!(engine.scan_count() >= 1, "the first pass runs immediately");
    assert!(
        engine.scan_count() <= 2,
        "passes must be ~10 s apart, saw {} in 2 s",
        engine.scan_count()
    );
}

#[test]
fn a_headless_engine_publishes_nowhere_and_reports_no_input_monitoring_need() {
    let clock = ReplayClock::new();
    let engine = BatteryEngine::headless(
        granted_source(Vec::new),
        ReceiverPreferences::new(Arc::new(MemoryPreferenceValues::new())),
        clock.receiver_clock(),
    );
    let engine = Arc::new(engine);
    engine.poll_once();
    assert!(engine.snapshot().is_empty());
    assert!(!engine.needs_input_monitoring());
    assert_eq!(
        engine.hid_access(),
        batteryharbor_engine::InputAccess::Granted
    );
}
