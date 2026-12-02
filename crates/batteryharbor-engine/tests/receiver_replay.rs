//! Ports of `ReceiverReplayTests.swift`: standard-HID reads, cache retention, and the rules
//! that decide which interface of a multi-interface receiver is queried.

mod replay;

use batteryharbor_core::protocols::standard::StandardBattery;
use batteryharbor_core::receiver_table::{Protocol, ReceiverTable};
use batteryharbor_engine::{MemoryPreferenceValues, ReceiverEndpoint};
use replay::{
    ReplayChannel, ReplayClock, ReplayPowerSources, feature_element, granted_source, replay_engine,
    standard_read, usb_info,
};
use std::sync::Arc;

/// A vendor application collection (0xff00/1) with a standard battery field inside it.
fn standard_descriptor(
    report_id: u8,
    logical_max: u8,
    feature_flags: u8,
    extra_feature: bool,
    page: u8,
    usage: u8,
) -> Vec<u8> {
    let mut descriptor: Vec<u8> = vec![0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x06, page, 0x00];
    if report_id != 0 {
        descriptor.extend([0x85, report_id]);
    }
    descriptor.extend([
        0x75,
        8,
        0x95,
        1,
        0x15,
        0,
        0x26,
        logical_max,
        0,
        0x09,
        usage,
        0xb1,
        feature_flags,
    ]);
    if extra_feature {
        // A second constant byte in the same report, so no single element holds the level.
        descriptor.extend([0xb1, 0x01]);
    }
    descriptor.push(0xc0);
    descriptor
}

fn standard_info(
    report_id: u8,
    logical_max: i32,
) -> batteryharbor_core::receiver_table::HIDDeviceInfo {
    let mut info = usb_info(0x1234, 0x5678, Some("Fixture dongle"), 0xff00, 1, 10);
    info.report_descriptor = standard_descriptor(
        report_id,
        u8::try_from(logical_max).unwrap_or(100),
        0x02,
        false,
        0x06,
        0x20,
    );
    info.battery_elements = vec![feature_element(0x0006, 0x0020, report_id, 0, logical_max)];
    info
}

fn endpoint(
    info: batteryharbor_core::receiver_table::HIDDeviceInfo,
    channel: &ReplayChannel,
) -> ReceiverEndpoint {
    ReceiverEndpoint::new(info, channel.factory())
}

fn engine_for(
    receiver: ReceiverEndpoint,
    clock: &ReplayClock,
) -> Arc<batteryharbor_engine::BatteryEngine> {
    replay_engine(
        granted_source(move || vec![receiver.clone()]),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        clock,
    )
}

#[test]
fn standard_hid_matches_and_reads_without_writing_a_report() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    channel.set_feature_read_response(|_, _| Some(vec![0x0b, 73]));
    let receiver = endpoint(standard_info(0x0b, 100), &channel);
    assert_eq!(ReceiverTable::kind(&receiver.info), Protocol::StandardHid);
    let engine = engine_for(receiver, &clock);

    engine.poll_once();

    let row = engine.snapshot().into_iter().next().expect("one row");
    let sample = row.sample.expect("a reading");
    assert_eq!(sample.percent, Some(73));
    assert_eq!(sample.updated, clock.date());
    assert_eq!(channel.operations(), vec![standard_read()]);
}

#[test]
fn invalid_standard_replies_keep_the_last_good_sample() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let report = Arc::new(std::sync::Mutex::new(Some(vec![0x0b, 73])));
    {
        let report = Arc::clone(&report);
        channel.set_feature_read_response(move |_, _| report.lock().unwrap().clone());
    }
    let engine = engine_for(endpoint(standard_info(0x0b, 100), &channel), &clock);
    engine.poll_once();
    let row = engine.snapshot().into_iter().next().expect("one row");
    let cached = row.sample.clone().expect("cached reading");

    let bad_reports: [Option<Vec<u8>>; 5] = [
        None,
        Some(vec![0x0b]),
        Some(vec![0x0a, 60]),
        Some(vec![0x0b, 101]),
        Some(vec![0x0b, 60, 0]),
    ];
    for bad in bad_reports {
        *report.lock().unwrap() = bad;
        clock.advance(1.0);
        engine.refresh(&row.id);
        engine.poll_once();
        assert_eq!(engine.snapshot()[0].sample, Some(cached.clone()));
    }
    let expected = vec![standard_read(); 6];
    assert_eq!(channel.operations(), expected);
}

#[test]
fn replay_restores_a_cached_reading_from_an_isolated_store() {
    let clock = ReplayClock::new();
    let defaults = Arc::new(MemoryPreferenceValues::new());
    let channel = ReplayChannel::new();
    channel.set_feature_read_response(|_, _| Some(vec![0x0b, 73]));
    let receiver = endpoint(standard_info(0x0b, 100), &channel);
    let source = granted_source(move || vec![receiver.clone()]);
    let first = replay_engine(
        source.clone(),
        Arc::clone(&defaults),
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );
    first.poll_once();
    let cached = first.snapshot()[0].sample.clone().expect("cached reading");

    clock.advance(60.0);
    channel.set_feature_read_response(|_, _| None);
    let restarted = replay_engine(
        source,
        defaults,
        Arc::new(ReplayPowerSources::new()),
        &clock,
    );
    restarted.poll_once();

    assert_eq!(restarted.snapshot()[0].id, first.snapshot()[0].id);
    assert_eq!(restarted.snapshot()[0].sample, Some(cached));
}

#[test]
fn a_first_timeout_does_not_invent_a_reading() {
    let channel = ReplayChannel::new();
    channel.set_feature_read_response(|_, _| None);
    let engine = engine_for(
        endpoint(standard_info(0x0b, 100), &channel),
        &ReplayClock::new(),
    );

    engine.poll_once();

    let row = engine.snapshot().into_iter().next().expect("one row");
    assert_eq!(row.sample, None);
    assert!(
        row.status.contains("标准 HID 电量字段暂无可读值"),
        "status was {:?}",
        row.status
    );
    assert_eq!(channel.operations(), vec![standard_read()]);
}

#[test]
fn an_unnumbered_report_scales_against_the_declared_maximum() {
    let channel = ReplayChannel::new();
    channel.set_feature_read_response(|_, _| Some(vec![100]));
    let engine = engine_for(
        endpoint(standard_info(0, 200), &channel),
        &ReplayClock::new(),
    );

    engine.poll_once();

    assert_eq!(
        engine.snapshot()[0].sample.as_ref().and_then(|s| s.percent),
        Some(50)
    );
    assert_eq!(
        channel.operations(),
        vec![replay::Operation::GetFeature(0, 1)]
    );
}

#[test]
fn relative_state_of_charge_is_a_recognised_percent_usage() {
    let field = StandardBattery::field(&[feature_element(0x0085, 0x0064, 0x0b, 0, 100)]);
    assert_eq!(field.expect("a field").label, "Relative State of Charge");
}

#[test]
fn the_vendor_protocol_wins_on_the_same_physical_receiver_in_either_order() {
    for fallback_first in [true, false] {
        let vendor_channel = ReplayChannel::new();
        vendor_channel.set_output_response(|_, _, _| None);
        let standard_channel = ReplayChannel::new();

        let mut vendor_info = usb_info(0x36b0, 0x3002, Some("Fixture dongle"), 0xff60, 0x61, 10);
        vendor_info.interface_number = Some(2);
        let mut standard_info = vendor_info.clone();
        standard_info.usage_page = 0xff00;
        standard_info.usage = 1;
        standard_info.interface_number = Some(1);
        standard_info.report_descriptor = standard_descriptor(0x0b, 100, 0x02, false, 0x06, 0x20);
        standard_info.battery_elements = vec![feature_element(0x0006, 0x0020, 0x0b, 0, 100)];

        assert_eq!(ReceiverTable::kind(&vendor_info), Protocol::Pmo);
        assert_eq!(ReceiverTable::kind(&standard_info), Protocol::StandardHid);

        let first = endpoint(vendor_info, &vendor_channel);
        let second = endpoint(standard_info, &standard_channel);
        let receivers = if fallback_first {
            vec![second, first]
        } else {
            vec![first, second]
        };
        let engine = replay_engine(
            granted_source(move || receivers.clone()),
            Arc::new(MemoryPreferenceValues::new()),
            Arc::new(ReplayPowerSources::new()),
            &ReplayClock::new(),
        );

        engine.poll_once();

        assert_eq!(vendor_channel.open_count(), 1);
        assert_eq!(
            vendor_channel.operation_count(),
            3,
            "PMO sends start, battery and stop"
        );
        assert_eq!(standard_channel.open_count(), 0);
        assert_eq!(engine.snapshot().len(), 1);
    }
}

#[test]
fn an_unrecognised_receiver_stays_present_after_another_receiver_reads() {
    let supported_channel = ReplayChannel::new();
    supported_channel.set_feature_read_response(|_, _| Some(vec![0x0b, 73]));
    let supported = endpoint(standard_info(0x0b, 100), &supported_channel);

    let mut unknown_info = supported.info.clone();
    unknown_info.location_id += 1;
    unknown_info.report_descriptor = standard_descriptor(0x0b, 100, 0x02, true, 0x06, 0x20);
    // A second constant byte shares the report, so no single element holds the level.
    unknown_info.battery_elements = Vec::new();
    let unknown_channel = ReplayChannel::new();
    let unknown = endpoint(unknown_info.clone(), &unknown_channel);

    let engine = replay_engine(
        granted_source(move || vec![supported.clone(), unknown.clone()]),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &ReplayClock::new(),
    );

    engine.poll_once();

    let row = engine
        .snapshot()
        .into_iter()
        .find(|row| row.physical == unknown_info.physical_id())
        .expect("the unrecognised dongle is still a row");
    assert!(row.connected);
    assert!(!row.selectable);
    assert_eq!(row.sample, None);
    assert_eq!(unknown_channel.open_count(), 0);
}

#[test]
fn unsupported_layouts_never_open_a_channel() {
    let mut mixed_report_ids = standard_descriptor(0, 100, 0x02, false, 0x06, 0x20);
    mixed_report_ids.pop();
    // A numbered Output after an unnumbered Feature.
    mixed_report_ids.extend([0x85, 0x02, 0x91, 0x01, 0xc0]);

    let mut missing_end = standard_descriptor(0x0b, 100, 0x02, false, 0x06, 0x20);
    missing_end.pop();

    let descriptors = [
        standard_descriptor(0x0b, 100, 0x02, true, 0x06, 0x20),
        standard_descriptor(0x0b, 100, 0x03, false, 0x06, 0x20),
        missing_end,
        mixed_report_ids,
        // Remaining Capacity, not a percentage.
        standard_descriptor(0x0b, 100, 0x02, false, 0x85, 0x66),
        // SMB Battery Mode, not a reading.
        standard_descriptor(0x0b, 100, 0x02, false, 0x85, 0x01),
    ];
    for descriptor in descriptors {
        let channel = ReplayChannel::new();
        let mut info = usb_info(0x1234, 0x5678, Some("Fixture dongle"), 0xff00, 1, 10);
        info.report_descriptor = descriptor;
        info.battery_elements = Vec::new();
        assert_eq!(ReceiverTable::kind(&info), Protocol::None);

        let engine = engine_for(endpoint(info, &channel), &ReplayClock::new());
        engine.poll_once();

        assert!(!engine.snapshot()[0].selectable);
        assert_eq!(engine.snapshot()[0].sample, None);
        assert_eq!(channel.open_count(), 0);
        assert!(channel.operations().is_empty());
    }
}
