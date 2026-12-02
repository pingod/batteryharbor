//! Ports of `ReceiverPollingReplayTests.swift`: the scheduler's cadence, the Logitech sweep's
//! yield-and-resume, the YJX listener that survives across passes, and the budget's exact
//! accounting.

mod replay;

use std::sync::{Arc, Mutex};

use batteryharbor_core::policy;
use batteryharbor_core::reading::BatteryReading;
use batteryharbor_core::wireless::DeviceSample;
use batteryharbor_engine::{
    BatteryEngine, MemoryPreferenceValues, ReceiverEndpoint, ReceiverPreferences, keys,
};
use replay::{
    Operation, ReplayChannel, ReplayClock, ReplayPowerSources, base64_decode, granted_source,
    identity_of, replay_engine, standard_read, usb_info,
};
use serde_json::{Value, json};

fn standard_receiver(channel: &ReplayChannel) -> ReceiverEndpoint {
    // The same single-byte Battery Strength field as in the standard-HID replays.
    let mut info = usb_info(0x1234, 0x5678, Some("Fixture dongle"), 0xff00, 1, 10);
    info.report_descriptor = vec![
        0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x06, 0x06, 0x00, 0x85, 0x0b, 0x75, 0x08, 0x95,
        1, 0x15, 0, 0x26, 100, 0, 0x09, 0x20, 0xb1, 0x02, 0xc0,
    ];
    info.battery_elements = vec![replay::feature_element(0x0006, 0x0020, 0x0b, 0, 100)];
    ReceiverEndpoint::new(info, channel.factory())
}

fn logitech_receiver(
    channel: &ReplayChannel,
    product_id: u16,
    location_id: u32,
) -> ReceiverEndpoint {
    // HID++ receiver with the six-byte short Output collection.
    let mut info = usb_info(0x046d, product_id, None, 0xff00, 1, location_id);
    info.report_descriptor = vec![
        0x06, 0x00, 0xff, 0x09, 1, 0xa1, 1, 0x85, 0x10, 0x75, 8, 0x95, 6, 0x09, 1, 0x91, 2, 0xc0,
    ];
    ReceiverEndpoint::new(info, channel.factory())
}

fn yjx_receiver(channel: &ReplayChannel) -> ReceiverEndpoint {
    // The confirmed receiver descriptor, not just its shared VID/PID.
    let descriptor = base64_decode(
        "BQEJAqEBCQGhAIUFBQkZASkQFQAlAZUQdQGBAgUBCTAJMRYBgCb/f5UCdRCBBgk4FYElf5UBdQiBBgUMCjgClQGBBsDABQEJBqEBhQKVcHUBFQAlAQUHGQAq/wCBAsAFDAkBoQGFAxkBKv8DFQEm/wOVAXUQgQDABQEJgKEBhQQZgSmDFQAlAZUDdQGBApUFgQHABqv/CQChAYWrFQAm/wAZACr/AJU9dQiBAhkAKv8AlT11CJECwAYB/wkQoQGF8BUAJv8AGQEpCJU/dQiBAhkBKQiRAsA=",
    );
    let mut info = usb_info(0xa8a5, 0x2255, Some("USB Receiver"), 1, 2, 30);
    info.report_descriptor = descriptor;
    ReceiverEndpoint::new(info, channel.factory())
}

fn row_for(
    engine: &Arc<BatteryEngine>,
    receiver: &ReceiverEndpoint,
) -> Option<batteryharbor_engine::WirelessRow> {
    let physical = receiver.info.physical_id();
    engine
        .snapshot()
        .into_iter()
        .find(|row| row.physical == physical)
}

#[test]
fn a_silent_logitech_yields_and_resumes_before_backing_off() {
    let clock = ReplayClock::new();
    let silent = ReplayChannel::new();
    let healthy_channel = ReplayChannel::new();
    let logitech = logitech_receiver(&silent, 0xc52b, 20);
    let healthy = standard_receiver(&healthy_channel);
    let logitech_id = logitech.info.physical_id();
    let healthy_id = healthy.info.physical_id();
    assert!(logitech_id < healthy_id);

    let contacts = Arc::new(Mutex::new(Vec::<String>::new()));
    let healthy_percent = Arc::new(Mutex::new(73u8));
    {
        let contacts = Arc::clone(&contacts);
        let healthy_percent = Arc::clone(&healthy_percent);
        let healthy_id = healthy_id.clone();
        healthy_channel.set_feature_read_response(move |_, _| {
            contacts.lock().unwrap().push(healthy_id.clone());
            Some(vec![0x0b, *healthy_percent.lock().unwrap()])
        });
    }
    {
        let contacts = Arc::clone(&contacts);
        let clock = clock.clone();
        let logitech_id = logitech_id.clone();
        silent.set_output_response(move |_, _, timeout| {
            contacts.lock().unwrap().push(logitech_id.clone());
            clock.advance(timeout);
            None
        });
    }

    let receivers = Arc::new(Mutex::new(vec![healthy.clone()]));
    let engine = replay_engine(
        granted_source({
            let receivers = Arc::clone(&receivers);
            move || receivers.lock().unwrap().clone()
        }),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );
    engine.poll_once();
    let previous = row_for(&engine, &healthy)
        .expect("healthy row")
        .sample
        .expect("reading");
    assert_eq!(previous.percent, Some(73));
    assert_eq!(healthy_channel.operations(), vec![standard_read()]);

    // Kick puts the new dongle and the existing healthy receiver due on the same tick.
    contacts.lock().unwrap().clear();
    receivers.lock().unwrap().push(logitech);
    *healthy_percent.lock().unwrap() = 64;
    clock.advance(1.0);
    engine.kick();

    let last_exchange_end = Arc::new(Mutex::new(clock.uptime()));
    let poll_slots = || -> Vec<u8> {
        let start = clock.uptime();
        let first_operation = silent.operation_count();
        engine.poll_once();
        let operations: Vec<Operation> = silent
            .operations()
            .into_iter()
            .skip(first_operation)
            .collect();
        if !operations.is_empty() {
            *last_exchange_end.lock().unwrap() = clock.uptime();
        }
        let mut protocol_wait = 0.0;
        let slots: Vec<u8> = operations
            .into_iter()
            .map(|operation| match operation {
                Operation::Output(report_id, payload, timeout) => {
                    assert_eq!(report_id, 0x10, "Expected a HID++ Output report");
                    protocol_wait += timeout;
                    *payload.first().expect("a slot byte")
                }
                _ => panic!("Expected a HID++ Output report"),
            })
            .collect();
        assert!(
            (clock.uptime() - start - protocol_wait).abs() <= 0.001,
            "uptime moved by more than the scripted protocol waits"
        );
        assert!(
            protocol_wait <= 2.01,
            "A silent receiver must not overrun the pass budget"
        );
        slots
    };

    let first_pass = poll_slots();
    assert_eq!(
        contacts.lock().unwrap().first(),
        Some(&logitech_id),
        "Logitech must go first when due times tie"
    );
    assert!(!first_pass.is_empty());
    assert!(
        !first_pass.contains(&6),
        "The slow sweep should yield with slots left to probe"
    );

    clock.advance(1.0);
    let mut resumed_passes = vec![poll_slots()];
    let updated = row_for(&engine, &healthy)
        .expect("healthy row")
        .sample
        .expect("reading");
    assert_eq!(
        updated.percent,
        Some(64),
        "The competing receiver must update by the next tick"
    );
    assert!(updated.updated > previous.updated);
    assert_eq!(
        healthy_channel.operations(),
        vec![standard_read(), standard_read()]
    );

    for _ in 0..6 {
        clock.advance(1.0);
        resumed_passes.push(poll_slots());
    }
    let resumed_slots: Vec<u8> = resumed_passes.iter().flatten().copied().collect();
    assert!(
        resumed_slots.contains(&6),
        "A resumed sweep must actually send a high-slot probe"
    );
    assert!(
        resumed_passes
            .iter()
            .any(|pass| pass.first().copied().unwrap_or(0) > 1),
        "Continuation must not always restart at slot 1"
    );
    let mut all_slots: Vec<u8> = first_pass
        .iter()
        .chain(resumed_slots.iter())
        .copied()
        .collect();
    all_slots.sort_unstable();
    all_slots.dedup();
    assert_eq!(all_slots, vec![1, 2, 3, 4, 5, 6]);
    assert!(
        !engine
            .snapshot()
            .iter()
            .any(|row| row.physical == logitech_id && row.sample.is_some())
    );

    // A completed empty sweep earns the first failure's normal delay, not a tight loop or the
    // longer delay that would follow counting every yielded slice as a failure.
    let retry_at = *last_exchange_end.lock().unwrap() + policy::RETRY_DELAY;
    clock.advance(1.0);
    assert!(
        poll_slots().is_empty(),
        "A completed sweep must not restart on the next tick"
    );
    clock.advance((retry_at - 5.0 - clock.uptime()).max(0.0));
    assert!(
        poll_slots().is_empty(),
        "A complete silent sweep must back off before retrying"
    );
    clock.advance((retry_at + 5.0 - clock.uptime()).max(0.0));
    assert!(
        !poll_slots().is_empty(),
        "A complete silent sweep must retry after the initial backoff"
    );
    assert_eq!(
        healthy_channel.operations(),
        vec![standard_read(), standard_read()]
    );
}

#[test]
fn a_deferred_receiver_keeps_its_turn_when_it_could_not_start_a_probe() {
    let clock = ReplayClock::new();
    let a = ReplayChannel::new();
    let b = ReplayChannel::new();
    let first = logitech_receiver(&a, 0xc52b, 20);
    let second = logitech_receiver(&b, 0xc52b, 30);
    let defaults = Arc::new(MemoryPreferenceValues::new());
    let mut known = serde_json::Map::new();
    for receiver in [&first, &second] {
        let physical = receiver.info.physical_id();
        known.insert(
            identity_of(&physical, 1),
            json!({"physical": physical, "name": "Fixture mouse", "category": "Mouse"}),
        );
    }
    defaults.insert(keys::KNOWN, Value::Object(known));
    for channel in [&a, &b] {
        let clock = clock.clone();
        channel.set_output_response(move |_, _, timeout| {
            clock.advance(timeout);
            None
        });
    }
    let engine = replay_engine(
        granted_source({
            let first = first.clone();
            let second = second.clone();
            move || vec![first.clone(), second.clone()]
        }),
        defaults,
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );

    engine.poll_once();
    assert!(!a.operations().is_empty());
    assert!(
        b.operations().is_empty(),
        "Neither of the second receiver's verified exchanges fits"
    );
    let first_count = a.operation_count();
    clock.advance(1.0);
    engine.poll_once();
    assert!(
        !b.operations().is_empty(),
        "Not being served must not reorder this job behind its peer"
    );
    assert_eq!(
        a.operation_count(),
        first_count,
        "The second receiver gets the full window this time"
    );
}

#[test]
fn a_g304_falls_back_after_an_explicit_rejection_and_a_kick_still_scans_all_slots() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = logitech_receiver(&channel, 0xc53f, 20);
    let engine = replay_engine(
        granted_source({
            let receiver = receiver.clone();
            move || vec![receiver.clone()]
        }),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );

    let root_features = Arc::new(Mutex::new(Vec::<u16>::new()));
    let visited_slots = Arc::new(Mutex::new(std::collections::BTreeSet::<u8>::new()));
    {
        let root_features = Arc::clone(&root_features);
        let visited_slots = Arc::clone(&visited_slots);
        channel.set_output_response(move |_, payload, _| {
            assert_eq!(payload.len(), 6, "Bad synthetic HID++ query");
            let slot = payload[0];
            let index = payload[1];
            let function = payload[2];
            visited_slots.lock().unwrap().insert(slot);
            let error = (0x10, vec![0x10, slot, 0x8f, index, function, 0x08, 0]);
            if slot != 1 {
                return Some(error);
            }
            if index == 0 {
                let feature = u16::from(payload[3]) << 8 | u16::from(payload[4]);
                root_features.lock().unwrap().push(feature);
                if feature == 0x1000 {
                    return Some((0x10, vec![0x10, slot, 0, function, 5, 0, 0]));
                }
                // Unified Battery and optional name metadata may be rejected.
                return Some(error);
            }
            if index == 5 {
                return Some((0x10, vec![0x10, slot, index, function, 78, 0, 0]));
            }
            panic!("Unexpected feature index {index}");
        });
    }

    engine.refresh(&identity_of(&receiver.info.physical_id(), 1));
    engine.kick();
    engine.poll_once();

    let features = root_features.lock().unwrap().clone();
    assert_eq!(&features[..2], &[0x1004, 0x1000]);
    assert_eq!(
        engine.snapshot()[0].sample.as_ref().and_then(|s| s.percent),
        Some(78)
    );
    let visited = visited_slots.lock().unwrap().clone();
    assert_eq!(
        visited,
        std::collections::BTreeSet::from([1, 2, 3, 4, 5, 6]),
        "A full refresh subsumes a queued slot refresh"
    );
}

#[test]
fn a_synchronous_feature_failure_backs_off_even_when_it_exceeds_the_budget() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = standard_receiver(&channel);
    {
        let clock = clock.clone();
        channel.set_feature_read_response(move |_, _| {
            clock.advance(2.5);
            None
        });
    }
    let engine = replay_engine(
        granted_source({
            let receiver = receiver.clone();
            move || vec![receiver.clone()]
        }),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );

    engine.poll_once();
    assert_eq!(channel.operations(), vec![standard_read()]);
    clock.advance(1.0);
    engine.poll_once();
    assert_eq!(channel.operations(), vec![standard_read()]);
    clock.advance(policy::RETRY_DELAY);
    engine.poll_once();
    assert_eq!(channel.operations(), vec![standard_read(), standard_read()]);
}

#[test]
fn repeated_driver_overruns_do_not_immediately_restart_a_deferred_hidpp_exchange() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = logitech_receiver(&channel, 0xc52b, 20);
    {
        let clock = clock.clone();
        channel.set_output_response(move |_, _, _| {
            clock.advance(1.01);
            None
        });
    }
    let engine = replay_engine(
        granted_source({
            let receiver = receiver.clone();
            move || vec![receiver.clone()]
        }),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );
    engine.poll_once();
    assert_eq!(channel.operation_count(), 2);
    clock.advance(1.0);
    engine.poll_once();
    assert_eq!(channel.operation_count(), 2);
    clock.advance(policy::RETRY_DELAY);
    engine.poll_once();
    assert!(
        channel.operation_count() > 2,
        "The sweep can resume after the driver delay"
    );
}

#[test]
fn a_yjx_reply_and_push_update_without_rescanning_or_rereading() {
    for reply_id in [0xf0u8, 0xabu8] {
        assert_yjx_reply_and_push(reply_id);
    }
}

fn assert_yjx_reply_and_push(reply_id: u8) {
    let clock = ReplayClock::new();
    let yjx_channel = ReplayChannel::new();
    let healthy_channel = ReplayChannel::new();
    let yjx = yjx_receiver(&yjx_channel);
    let healthy = standard_receiver(&healthy_channel);
    let defaults = Arc::new(MemoryPreferenceValues::new());
    let publisher = Arc::new(ReplayPowerSources::new());
    let yjx_identity = identity_of(&yjx.info.physical_id(), 0);
    ReceiverPreferences::new(
        Arc::clone(&defaults) as Arc<dyn batteryharbor_engine::PreferenceValues>
    )
    .set_mapped(&yjx_identity, true);
    healthy_channel.set_feature_read_response(|_, _| Some(vec![0x0b, 73]));
    yjx_channel.set_output_response(move |report_id, payload, _| {
        assert_eq!(report_id, 0xf0, "Expected the YJX Output report 0xf0");
        if payload == batteryharbor_core::protocols::yjx::online_query() {
            return Some((
                0xf0,
                if reply_id == 0xf0 {
                    vec![0xf0, 0xed, 1]
                } else {
                    vec![0xed, 1]
                },
            ));
        }
        if payload == batteryharbor_core::protocols::yjx::battery_query() {
            // Replay a bare F0 payload and a reply with its native AB prefix.
            let body = vec![0x30, 0, 0, 0, 0, 0, 0, 46, 0];
            return Some((
                u32::from(reply_id),
                if reply_id == 0xab {
                    let mut frame = vec![0xab];
                    frame.extend(body);
                    frame
                } else {
                    body
                },
            ));
        }
        panic!("Unexpected YJX query");
    });
    let engine = replay_engine(
        granted_source({
            let yjx = yjx.clone();
            let healthy = healthy.clone();
            move || vec![yjx.clone(), healthy.clone()]
        }),
        defaults,
        Arc::clone(&publisher),
        &clock,
    );

    engine.poll_once();
    let active = BatteryReading {
        percent: Some(46),
        charging: Some(false),
        full: Some(false),
        ..BatteryReading::default()
    };
    assert_eq!(
        row_for(&engine, &yjx).and_then(|row| row.sample),
        Some(DeviceSample::new(&active, clock.date()))
    );
    assert_eq!(publisher.readings().get(&yjx_identity), Some(&active));
    let healthy_sample = row_for(&engine, &healthy)
        .and_then(|row| row.sample)
        .expect("healthy");
    let yjx_queries = yjx_channel.operations();
    assert_eq!(
        yjx_queries.len(),
        2,
        "One online query and one battery query"
    );
    assert_eq!(engine.scan_count(), 1);

    // Stay inside the normal enumeration interval. A reply delivered via exchange also invokes
    // the listener in the fake, just like a reply seen by the real channel.
    for _ in 0..2 {
        clock.advance(1.0);
        engine.poll_once();
    }
    assert_eq!(engine.scan_count(), 1);
    assert_eq!(yjx_channel.operations(), yjx_queries);
    assert_eq!(healthy_channel.operations(), vec![standard_read()]);

    clock.advance(1.0);
    yjx_channel.push(0xab, vec![0xab, 0x30, 0, 0, 0, 0, 0, 0, 59, 1]);
    engine.poll_once();
    let pushed = BatteryReading {
        percent: Some(59),
        charging: Some(true),
        full: Some(false),
        ..BatteryReading::default()
    };
    let pushed_sample = DeviceSample::new(&pushed, clock.date());
    assert_eq!(
        row_for(&engine, &yjx).and_then(|row| row.sample),
        Some(pushed_sample.clone())
    );
    assert_eq!(publisher.readings().get(&yjx_identity), Some(&pushed));

    for _ in 0..3 {
        clock.advance(1.0);
        engine.poll_once();
    }
    assert_eq!(engine.scan_count(), 1);
    assert_eq!(yjx_channel.operations(), yjx_queries);
    assert_eq!(healthy_channel.operations(), vec![standard_read()]);
    assert_eq!(
        row_for(&engine, &healthy).and_then(|row| row.sample),
        Some(healthy_sample)
    );
    assert_eq!(
        row_for(&engine, &yjx).and_then(|row| row.sample),
        Some(pushed_sample)
    );
    assert_eq!(publisher.readings().get(&yjx_identity), Some(&pushed));
}

#[test]
fn a_refresh_requested_during_the_same_receivers_query_runs_on_the_next_tick() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = standard_receiver(&channel);
    channel.set_feature_read_response(|_, _| Some(vec![0x0b, 73]));
    let engine = replay_engine(
        granted_source({
            let receiver = receiver.clone();
            move || vec![receiver.clone()]
        }),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );
    engine.poll_once();
    let identity = engine.snapshot()[0].id.clone();
    let timestamp = engine.snapshot()[0]
        .sample
        .as_ref()
        .expect("sample")
        .updated;

    let next_percent = Arc::new(Mutex::new(72u8));
    {
        let engine = Arc::downgrade(&engine);
        let next_percent = Arc::clone(&next_percent);
        let identity = identity.clone();
        channel.set_feature_read_response(move |_, _| {
            let percent = *next_percent.lock().unwrap();
            if percent == 72 {
                *next_percent.lock().unwrap() = 71;
                if let Some(engine) = engine.upgrade() {
                    engine.refresh(&identity);
                }
            }
            Some(vec![0x0b, percent])
        });
    }
    engine.refresh(&identity);
    clock.advance_uptime(1.0);
    engine.poll_once();
    assert_eq!(channel.operations(), vec![standard_read(), standard_read()]);
    assert_eq!(
        engine.snapshot()[0].sample.as_ref().and_then(|s| s.percent),
        Some(72)
    );

    clock.advance_uptime(1.0);
    engine.poll_once();
    let expected_reads = vec![standard_read(), standard_read(), standard_read()];
    assert_eq!(
        channel.operations(),
        expected_reads,
        "The in-flight request belongs to the next tick"
    );
    assert_eq!(
        engine.snapshot()[0].sample.as_ref().and_then(|s| s.percent),
        Some(71)
    );
    assert_eq!(
        engine.snapshot()[0].sample.as_ref().map(|s| s.updated),
        Some(timestamp)
    );
    assert_eq!(engine.scan_count(), 1);

    // The successful replies share a wall timestamp. Neither should schedule a failure retry.
    clock.advance(policy::MAX_RETRY_DELAY + 1.0);
    engine.poll_once();
    assert_eq!(channel.operations(), expected_reads);
}

#[test]
fn wall_clock_jumps_do_not_advance_query_deadlines() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = standard_receiver(&channel);
    channel.set_feature_read_response(|_, _| Some(vec![0x0b, 73]));
    let engine = replay_engine(
        granted_source({
            let receiver = receiver.clone();
            move || vec![receiver.clone()]
        }),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );
    engine.poll_once();
    let original = engine.snapshot()[0].sample.clone().expect("sample");
    let uptime = clock.uptime();

    for jump in [86_400.0, -86_400.0] {
        clock.set_date(original.updated + jump);
        engine.poll_once();
        assert_eq!(clock.uptime(), uptime);
        assert_eq!(
            channel.operations(),
            vec![standard_read()],
            "A wall-clock jump of {jump}s must not request a read"
        );
        assert_eq!(engine.snapshot()[0].sample, Some(original.clone()));
    }

    // Advancing only uptime past a full interval plus any allowed jitter does make it due.
    clock.advance_uptime(2.0 * policy::DEFAULT_INTERVAL + 1.0);
    channel.set_feature_read_response(|_, _| Some(vec![0x0b, 64]));
    engine.poll_once();
    assert_eq!(channel.operations(), vec![standard_read(), standard_read()]);
    assert_eq!(
        engine.snapshot()[0].sample.as_ref().and_then(|s| s.percent),
        Some(64)
    );
    assert_eq!(
        engine.snapshot()[0].sample.as_ref().map(|s| s.updated),
        Some(clock.date())
    );
}
