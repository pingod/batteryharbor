//! Ports of `ReceiverStateReplayTests.swift`: what the engine is allowed to conclude about a
//! peripheral from a Compx receiver's replies, and what it must never conclude from silence.

mod replay;

use std::sync::{Arc, Mutex};

use batteryharbor_core::channel::ChannelError;
use batteryharbor_core::protocols::compx;
use batteryharbor_core::reading::BatteryReading;
use batteryharbor_core::receiver_table::{HIDDeviceInfo, Protocol, ReceiverTable};
use batteryharbor_core::wireless::{
    DeviceSample, WirelessPeripheralLink, WirelessReadIssue, WirelessReadingAvailability,
};
use batteryharbor_engine::{
    BatteryEngine, MemoryPreferenceValues, ReceiverEndpoint, ReceiverPreferences, ReceiverSource,
    WirelessRow,
};
use replay::{
    Operation, ReplayChannel, ReplayClock, ReplayPowerSources, granted_source, identity_of,
    replay_engine, usb_info,
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum CompxReply {
    Timeout,
    Offline,
    /// The link answered online; the battery reply may still carry no level.
    Online(Option<u8>),
}

/// The A9 Pro's primary usage is 0xff05, but its Compx collection is 0xff02/2. Report 8 is 16
/// bytes each way, excluding the ID.
fn a9_pro_info(location_id: u32, has_report_8: bool) -> HIDDeviceInfo {
    let mut descriptor: Vec<u8> = vec![
        0x06, 0x05, 0xff, 0x09, 1, 0xa1, 1, 0x85, 9, 0x15, 0, 0x26, 0xff, 0, 0x75, 8, 0x95, 1,
        0x09, 1, 0x81, 2, 0xc0,
    ];
    if has_report_8 {
        descriptor.extend([
            0x06, 0x02, 0xff, 0x09, 2, 0xa1, 1, 0x85, 8, 0x75, 8, 0x95, 16, 0x19, 1, 0x29, 16,
            0x81, 2, 0x19, 1, 0x29, 16, 0x91, 2, 0xc0,
        ]);
    }
    let mut info = usb_info(
        0x373b,
        0x11d9,
        Some("ATK A9 Pro 8K Dongle"),
        0xff05,
        1,
        location_id,
    );
    info.report_descriptor = descriptor;
    info
}

fn a9_pro(channel: &ReplayChannel, location_id: u32) -> ReceiverEndpoint {
    ReceiverEndpoint::new(a9_pro_info(location_id, true), channel.factory())
}

fn identity_of_receiver(receiver: &ReceiverEndpoint) -> String {
    identity_of(&receiver.info.physical_id(), 0)
}

/// Installs the Compx script: only read-only report-8 queries, and the reply shape the Swift
/// fixture produced.
fn script(channel: &ReplayChannel, clock: &ReplayClock, reply: Arc<Mutex<CompxReply>>) {
    let clock = clock.clone();
    channel.set_output_response(move |report_id, payload, timeout| {
        assert_eq!(report_id, 8, "Expected a read-only Compx report 8 query");
        let command = *payload.first().expect("a command byte");
        let expected = compx::query(command).expect("a known Compx command");
        assert_eq!(payload, expected.as_slice());
        let reply = *reply.lock().unwrap();
        let value: u8 = match (reply, command) {
            (CompxReply::Timeout, 3) | (CompxReply::Online(None), 4) => {
                clock.advance(timeout);
                return None;
            }
            (CompxReply::Offline, 3) => 0,
            (CompxReply::Online(_), 3) => 1,
            (CompxReply::Online(Some(level)), 4) => level,
            _ => panic!("Unexpected Compx command {command} for this replay step"),
        };
        // Same report-ID-prefixed reply and checksum layout as the protocol tests.
        let mut frame = vec![0u8; 17];
        frame[0] = 8;
        frame[1] = command;
        frame[5] = if command == 3 { 1 } else { 2 };
        frame[6] = value;
        let sum = frame[..16]
            .iter()
            .fold(0u8, |total, byte| total.wrapping_add(*byte));
        frame[16] = 0x55u8.wrapping_sub(sum);
        Some((8, frame))
    });
}

fn commands(channel: &ReplayChannel, starting_at: usize) -> Vec<Option<u8>> {
    channel
        .operations()
        .into_iter()
        .skip(starting_at)
        .map(|operation| match operation {
            Operation::Output(8, payload, _) => payload.first().copied(),
            _ => None,
        })
        .collect()
}

fn assert_commands(expected: &[u8], channel: &ReplayChannel, starting_at: usize) {
    let expected: Vec<Option<u8>> = expected.iter().copied().map(Some).collect();
    assert_eq!(commands(channel, starting_at), expected);
}

fn row(engine: &Arc<BatteryEngine>, id: &str) -> WirelessRow {
    let rows = engine.snapshot();
    assert_eq!(
        rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>(),
        vec![id.to_string()]
    );
    rows.into_iter().find(|row| row.id == id).expect("the row")
}

fn mapped_defaults(id: &str) -> Arc<MemoryPreferenceValues> {
    let defaults = Arc::new(MemoryPreferenceValues::new());
    ReceiverPreferences::new(
        Arc::clone(&defaults) as Arc<dyn batteryharbor_engine::PreferenceValues>
    )
    .set_mapped(id, true);
    defaults
}

#[test]
fn a_deferred_battery_query_does_not_turn_a_cached_value_into_a_current_one() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = a9_pro(&channel, 0x03110000);
    let id = identity_of_receiver(&receiver);
    let publisher = Arc::new(ReplayPowerSources::new());
    let defaults = mapped_defaults(&id);
    let reply = Arc::new(Mutex::new(CompxReply::Online(Some(85))));
    script(&channel, &clock, Arc::clone(&reply));
    let engine = replay_engine(
        granted_source({
            let receiver = receiver.clone();
            move || vec![receiver.clone()]
        }),
        defaults,
        Arc::clone(&publisher),
        &clock,
    );

    engine.poll_once();
    let original = row(&engine, &id);
    assert_eq!(
        original.reading_availability,
        WirelessReadingAvailability::Current
    );

    *reply.lock().unwrap() = CompxReply::Timeout;
    clock.advance(1.0);
    engine.refresh(&id);
    engine.poll_once();
    assert_eq!(
        engine.snapshot()[0].reading_availability,
        WirelessReadingAvailability::Cached
    );

    // A valid link response at the end of a stalled driver call leaves too little budget for
    // a complete battery transaction. The prior result still applies.
    *reply.lock().unwrap() = CompxReply::Online(None);
    let stall = {
        let clock = clock.clone();
        let reply = Arc::clone(&reply);
        move |report_id: u8, payload: &[u8], timeout: f64| {
            if payload.first() == Some(&3) {
                clock.advance(1.9);
            }
            replay_compx_reply(&clock, &reply, report_id, payload, timeout)
        }
    };
    channel.set_output_response(stall);
    clock.advance(1.0);
    engine.refresh(&id);
    engine.poll_once();

    let after = row(&engine, &id);
    assert_eq!(after.peripheral_link, WirelessPeripheralLink::Online);
    assert_eq!(
        after.reading_availability,
        WirelessReadingAvailability::Cached
    );
    assert_eq!(after.read_issue, Some(WirelessReadIssue::NoResponse));
    assert_eq!(after.sample, original.sample);
    assert!(after.published);
}

/// The reply half of [`script`], factored out so a test can wrap it with its own delay.
fn replay_compx_reply(
    clock: &ReplayClock,
    reply: &Mutex<CompxReply>,
    report_id: u8,
    payload: &[u8],
    timeout: f64,
) -> Option<(u32, Vec<u8>)> {
    assert_eq!(report_id, 8);
    let command = *payload.first().expect("a command byte");
    let reply = *reply.lock().unwrap();
    let value: u8 = match (reply, command) {
        (CompxReply::Timeout, 3) | (CompxReply::Online(None), 4) => {
            clock.advance(timeout);
            return None;
        }
        (CompxReply::Offline, 3) => 0,
        (CompxReply::Online(_), 3) => 1,
        (CompxReply::Online(Some(level)), 4) => level,
        _ => panic!("Unexpected Compx command {command}"),
    };
    let mut frame = vec![0u8; 17];
    frame[0] = 8;
    frame[1] = command;
    frame[5] = if command == 3 { 1 } else { 2 };
    frame[6] = value;
    let sum = frame[..16]
        .iter()
        .fold(0u8, |total, byte| total.wrapping_add(*byte));
    frame[16] = 0x55u8.wrapping_sub(sum);
    Some((8, frame))
}

#[test]
fn a_busy_interface_does_not_republish_an_old_cache_after_a_silent_recovery() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = a9_pro(&channel, 0x03110000);
    let id = identity_of_receiver(&receiver);
    let publisher = Arc::new(ReplayPowerSources::new());
    let defaults = mapped_defaults(&id);
    let reply = Arc::new(Mutex::new(CompxReply::Online(Some(85))));
    script(&channel, &clock, Arc::clone(&reply));
    let engine = replay_engine(
        granted_source({
            let receiver = receiver.clone();
            move || vec![receiver.clone()]
        }),
        defaults,
        Arc::clone(&publisher),
        &clock,
    );

    engine.poll_once();
    let before = row(&engine, &id);
    assert!(before.published);

    channel.set_open_error(Some(ChannelError::Io(libc::EBUSY)));
    clock.advance(1.0);
    engine.refresh(&id);
    engine.poll_once();
    assert_eq!(
        engine.snapshot()[0].read_issue,
        Some(WirelessReadIssue::InterfaceUnavailable)
    );
    assert!(!engine.snapshot()[0].published);
    assert_eq!(publisher.withdrawals(), vec![id.clone()]);

    channel.set_open_error(None);
    *reply.lock().unwrap() = CompxReply::Timeout;
    clock.advance(1.0);
    engine.refresh(&id);
    engine.poll_once();
    let recovered = row(&engine, &id);
    assert_eq!(recovered.read_issue, Some(WirelessReadIssue::NoResponse));
    assert_eq!(recovered.sample, before.sample);
    assert_eq!(
        recovered.reading_availability,
        WirelessReadingAvailability::Cached
    );
    assert!(!recovered.published);
    assert!(publisher.readings().is_empty());
}

#[test]
fn a_same_address_replacement_needs_a_new_battery_response() {
    let clock = ReplayClock::new();
    let previous = ReplayChannel::new();
    let next = ReplayChannel::new();
    script(
        &previous,
        &clock,
        Arc::new(Mutex::new(CompxReply::Online(Some(85)))),
    );
    script(&next, &clock, Arc::new(Mutex::new(CompxReply::Timeout)));

    let info = a9_pro_info(0x03110000, true);
    let mut endpoint =
        ReceiverEndpoint::new(info.clone(), previous.factory()).with_generation(Some(1));
    let id = identity_of(&info.physical_id(), 0);
    let defaults = mapped_defaults(&id);
    let publisher = Arc::new(ReplayPowerSources::new());
    let receivers = Arc::new(Mutex::new(vec![endpoint.clone()]));
    let engine = replay_engine(
        granted_source({
            let receivers = Arc::clone(&receivers);
            move || receivers.lock().unwrap().clone()
        }),
        defaults,
        Arc::clone(&publisher),
        &clock,
    );
    engine.poll_once();
    let before = row(&engine, &id);
    assert!(before.published);

    endpoint = ReceiverEndpoint::new(info, next.factory()).with_generation(Some(2));
    *receivers.lock().unwrap() = vec![endpoint];
    clock.advance(batteryharbor_engine::ENUMERATE_INTERVAL);
    engine.poll_once();

    let after = row(&engine, &id);
    assert!(
        after.receiver_present(),
        "No intervening scan saw the receiver absent"
    );
    assert_eq!(after.peripheral_link, WirelessPeripheralLink::Unconfirmed);
    assert_eq!(
        after.reading_availability,
        WirelessReadingAvailability::Cached
    );
    assert_eq!(after.sample, before.sample);
    assert!(after.mapped);
    assert!(!after.published);
    assert_eq!(publisher.withdrawals(), vec![id.clone()]);
    assert_commands(&[3], &next, 0);
}

#[test]
fn an_explicit_offline_withdraws_until_a_new_battery_reading() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = a9_pro(&channel, 0x03110000);
    let id = identity_of_receiver(&receiver);
    let defaults = Arc::new(MemoryPreferenceValues::new());
    let preferences = ReceiverPreferences::new(
        Arc::clone(&defaults) as Arc<dyn batteryharbor_engine::PreferenceValues>
    );
    preferences.set_mapped(&id, true);
    let publisher = Arc::new(ReplayPowerSources::new());
    let reply = Arc::new(Mutex::new(CompxReply::Online(Some(85))));
    script(&channel, &clock, Arc::clone(&reply));
    assert_eq!(ReceiverTable::kind(&receiver.info), Protocol::Compx);
    let engine = replay_engine(
        granted_source({
            let receiver = receiver.clone();
            move || vec![receiver.clone()]
        }),
        defaults,
        Arc::clone(&publisher),
        &clock,
    );

    engine.poll_once();
    assert_commands(&[3, 4], &channel, 0);

    let initial = row(&engine, &id);
    let reading = BatteryReading::from_level(85, false).expect("a level");
    let sample = DeviceSample::new(&reading, clock.date());
    assert!(initial.receiver_present());
    assert!(initial.connected);
    assert_eq!(initial.peripheral_link, WirelessPeripheralLink::Online);
    assert_eq!(
        initial.reading_availability,
        WirelessReadingAvailability::Current
    );
    assert_eq!(initial.read_issue, None);
    assert_eq!(initial.sample, Some(sample.clone()));
    assert_eq!(initial.sampled_since, Some(sample.updated));
    assert!(initial.mapped);
    assert!(initial.published);
    assert_eq!(publisher.readings().get(&id), Some(&reading));
    assert!(publisher.withdrawals().is_empty());

    let refresh = |next: CompxReply, expected: &[u8]| {
        *reply.lock().unwrap() = next;
        clock.advance(1.0);
        let start = channel.operation_count();
        engine.refresh(&id);
        engine.poll_once();
        assert_commands(expected, &channel, start);
        row(&engine, &id)
    };
    let assert_cached = |row: &WirelessRow, still_published: bool| {
        assert!(row.receiver_present());
        assert!(row.connected);
        assert_eq!(
            row.reading_availability,
            WirelessReadingAvailability::Cached
        );
        assert_eq!(
            row.sample,
            Some(sample.clone()),
            "A failed read must not change the sample or its timestamp"
        );
        assert!(row.mapped);
        assert!(preferences.mapped(&id));
        assert_eq!(row.published, still_published);
        let expected = if still_published {
            std::collections::BTreeMap::from([(id.clone(), reading.clone())])
        } else {
            std::collections::BTreeMap::new()
        };
        assert_eq!(publisher.readings(), expected);
        let withdrawals = if still_published {
            Vec::new()
        } else {
            vec![id.clone()]
        };
        assert_eq!(publisher.withdrawals(), withdrawals);
    };

    let silent = refresh(CompxReply::Timeout, &[3]);
    assert_eq!(silent.peripheral_link, WirelessPeripheralLink::Unconfirmed);
    assert_eq!(silent.read_issue, Some(WirelessReadIssue::NoResponse));
    assert_cached(&silent, true);

    let offline = refresh(CompxReply::Offline, &[3]);
    assert_eq!(offline.peripheral_link, WirelessPeripheralLink::Offline);
    assert_cached(&offline, false);

    let silent_after_offline = refresh(CompxReply::Timeout, &[3]);
    assert_eq!(
        silent_after_offline.peripheral_link,
        WirelessPeripheralLink::Offline
    );
    assert_eq!(
        silent_after_offline.read_issue,
        Some(WirelessReadIssue::NoResponse)
    );
    assert_cached(&silent_after_offline, false);

    let online_without_level = refresh(CompxReply::Online(None), &[3, 4]);
    assert_eq!(
        online_without_level.peripheral_link,
        WirelessPeripheralLink::Online
    );
    assert_eq!(
        online_without_level.read_issue,
        Some(WirelessReadIssue::NoBatteryLevel)
    );
    assert_cached(&online_without_level, false);

    let recovered = refresh(CompxReply::Online(Some(62)), &[3, 4]);
    let updated = BatteryReading::from_level(62, false).expect("a level");
    assert!(recovered.receiver_present());
    assert_eq!(recovered.peripheral_link, WirelessPeripheralLink::Online);
    assert_eq!(
        recovered.reading_availability,
        WirelessReadingAvailability::Current
    );
    assert_eq!(recovered.read_issue, None);
    assert_eq!(
        recovered.sample,
        Some(DeviceSample::new(&updated, clock.date()))
    );
    assert_eq!(recovered.sampled_since, Some(clock.date()));
    assert_ne!(recovered.sampled_since, initial.sampled_since);
    assert!(recovered.mapped);
    assert!(recovered.published);
    assert_eq!(
        publisher.readings(),
        std::collections::BTreeMap::from([(id.clone(), updated)])
    );
    assert_eq!(publisher.withdrawals(), vec![id.clone()]);
}

#[test]
fn unplug_then_silent_replug_does_not_republish_the_cached_level() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = a9_pro(&channel, 0x03110000);
    let id = identity_of_receiver(&receiver);
    let defaults = mapped_defaults(&id);
    let publisher = Arc::new(ReplayPowerSources::new());
    script(
        &channel,
        &clock,
        Arc::new(Mutex::new(CompxReply::Online(Some(85)))),
    );
    let plugged = Arc::new(Mutex::new(vec![receiver]));
    let engine = replay_engine(
        granted_source({
            let plugged = Arc::clone(&plugged);
            move || plugged.lock().unwrap().clone()
        }),
        defaults,
        Arc::clone(&publisher),
        &clock,
    );

    engine.poll_once();
    let initial = row(&engine, &id);
    let sample = initial.sample.clone().expect("a reading");
    assert!(initial.published);
    assert_eq!(publisher.readings()[&id].percent, Some(85));

    *plugged.lock().unwrap() = Vec::new();
    clock.advance(1.0);
    engine.kick();
    engine.poll_once();
    let unplugged = row(&engine, &id);
    assert!(!unplugged.receiver_present());
    assert!(!unplugged.connected);
    assert_eq!(
        unplugged.peripheral_link,
        WirelessPeripheralLink::Unconfirmed
    );
    assert_eq!(
        unplugged.reading_availability,
        WirelessReadingAvailability::Cached
    );
    assert_eq!(unplugged.sample, Some(sample.clone()));
    assert!(unplugged.mapped);
    assert!(!unplugged.published);
    assert!(publisher.readings().is_empty());
    assert_eq!(publisher.withdrawals(), vec![id.clone()]);

    let replugged_channel = ReplayChannel::new();
    script(
        &replugged_channel,
        &clock,
        Arc::new(Mutex::new(CompxReply::Timeout)),
    );
    *plugged.lock().unwrap() = vec![a9_pro(&replugged_channel, 0x03110000)];
    clock.advance(1.0);
    engine.kick();
    engine.poll_once();
    assert_commands(&[3], &replugged_channel, 0);

    let replugged = row(&engine, &id);
    assert!(replugged.receiver_present());
    assert!(replugged.connected);
    assert_eq!(
        replugged.peripheral_link,
        WirelessPeripheralLink::Unconfirmed
    );
    assert_eq!(
        replugged.reading_availability,
        WirelessReadingAvailability::Cached
    );
    assert_eq!(replugged.read_issue, Some(WirelessReadIssue::NoResponse));
    assert_eq!(replugged.sample, Some(sample));
    assert!(replugged.mapped);
    assert!(!replugged.published);
    assert!(publisher.readings().is_empty());
    assert_eq!(
        publisher.withdrawals(),
        vec![id],
        "The replug must not even transiently republish the cached level"
    );
}

#[test]
fn input_monitoring_denial_is_different_from_a_busy_interface() {
    let clock = ReplayClock::new();
    let channel = ReplayChannel::new();
    let receiver = a9_pro(&channel, 0x03110000);
    let id = identity_of_receiver(&receiver);
    let access = Arc::new(Mutex::new(batteryharbor_engine::InputAccess::Denied));
    channel.set_open_error(Some(ChannelError::NotPermitted));
    let engine = Arc::new(BatteryEngine::new(
        ReceiverSource::new(
            {
                let receiver = receiver.clone();
                move || vec![receiver.clone()]
            },
            {
                let access = Arc::clone(&access);
                move || *access.lock().unwrap()
            },
        ),
        ReceiverPreferences::new(Arc::new(MemoryPreferenceValues::new())),
        Arc::new(ReplayPowerSources::new()),
        clock.receiver_clock(),
        true,
    ));

    engine.poll_once();
    let denied = row(&engine, &id);
    assert!(engine.needs_input_monitoring());
    assert!(denied.receiver_present());
    assert_eq!(denied.peripheral_link, WirelessPeripheralLink::Unconfirmed);
    assert_eq!(
        denied.reading_availability,
        WirelessReadingAvailability::Unavailable
    );
    assert_eq!(
        denied.read_issue,
        Some(WirelessReadIssue::InputMonitoringDenied)
    );
    assert_eq!(denied.sample, None);
    assert!(channel.operations().is_empty());

    *access.lock().unwrap() = batteryharbor_engine::InputAccess::Granted;
    channel.set_open_error(Some(ChannelError::Io(libc::EBUSY)));
    let prior_open_count = channel.open_count();
    clock.advance(1.0);
    engine.kick();
    engine.poll_once();
    let busy = row(&engine, &id);
    assert!(!engine.needs_input_monitoring());
    assert!(busy.receiver_present());
    assert_eq!(busy.peripheral_link, WirelessPeripheralLink::Unconfirmed);
    assert_eq!(
        busy.reading_availability,
        WirelessReadingAvailability::Unavailable
    );
    assert_eq!(
        busy.read_issue,
        Some(WirelessReadIssue::InterfaceUnavailable)
    );
    assert_eq!(busy.sample, None);
    assert_eq!(channel.open_count(), prior_open_count + 1);
    assert!(channel.operations().is_empty());
}

#[test]
fn an_unsupported_receiver_does_not_create_a_channel() {
    // A familiar VID/PID alone is not sufficient to use the Compx protocol.
    let info = a9_pro_info(0x03110000, false);
    assert_eq!(ReceiverTable::kind(&info), Protocol::None);
    let channel = ReplayChannel::new();
    let receiver = ReceiverEndpoint::new(info.clone(), channel.factory());
    let engine = replay_engine(
        granted_source(move || vec![receiver.clone()]),
        Arc::new(MemoryPreferenceValues::new()),
        Arc::new(ReplayPowerSources::new()),
        &ReplayClock::new(),
    );

    engine.poll_once();

    let unsupported = row(&engine, &identity_of(&info.physical_id(), 0));
    assert!(unsupported.receiver_present());
    assert!(unsupported.connected);
    assert!(!unsupported.selectable);
    assert_eq!(
        unsupported.peripheral_link,
        WirelessPeripheralLink::Unconfirmed
    );
    assert_eq!(
        unsupported.reading_availability,
        WirelessReadingAvailability::Unavailable
    );
    assert_eq!(
        unsupported.read_issue,
        Some(WirelessReadIssue::UnsupportedProtocol)
    );
    assert_eq!(unsupported.sample, None);
    assert_eq!(channel.open_count(), 0);
    assert!(!engine.needs_input_monitoring());
}

#[test]
fn moving_usb_ports_migrates_preferences_and_the_cached_reading() {
    let clock = ReplayClock::new();
    let defaults = Arc::new(MemoryPreferenceValues::new());
    let preferences = ReceiverPreferences::new(
        Arc::clone(&defaults) as Arc<dyn batteryharbor_engine::PreferenceValues>
    );
    let publisher = Arc::new(ReplayPowerSources::new());
    let old_channel = ReplayChannel::new();
    let original = a9_pro(&old_channel, 0x03110000);
    let original_id = identity_of_receiver(&original);
    preferences.set_mapped(&original_id, true);
    script(
        &old_channel,
        &clock,
        Arc::new(Mutex::new(CompxReply::Online(Some(85)))),
    );
    let plugged = Arc::new(Mutex::new(vec![original]));
    let engine = replay_engine(
        granted_source({
            let plugged = Arc::clone(&plugged);
            move || plugged.lock().unwrap().clone()
        }),
        Arc::clone(&defaults),
        Arc::clone(&publisher),
        &clock,
    );
    engine.poll_once();
    let initial = row(&engine, &original_id);
    let sample = initial.sample.clone().expect("a reading");
    assert!(initial.published);

    // Seed the independent preference keys directly; this tests identity adoption, not UI
    // deletion policy.
    preferences.set_device_names(std::collections::BTreeMap::from([(
        original_id.clone(),
        "Desk mouse".to_string(),
    )]));
    preferences.set_deleted_devices(std::collections::BTreeMap::from([(
        original_id.clone(),
        false,
    )]));

    let moved_channel = ReplayChannel::new();
    let moved = a9_pro(&moved_channel, 0x03220000);
    let moved_id = identity_of_receiver(&moved);
    assert_ne!(moved_id, original_id);
    script(
        &moved_channel,
        &clock,
        Arc::new(Mutex::new(CompxReply::Timeout)),
    );
    *plugged.lock().unwrap() = vec![moved];
    clock.advance(1.0);
    engine.kick();
    engine.poll_once();

    assert_commands(&[3], &moved_channel, 0);
    let adopted = row(&engine, &moved_id);
    assert_eq!(
        preferences.device_names(),
        std::collections::BTreeMap::from([(moved_id.clone(), "Desk mouse".to_string())])
    );
    assert_eq!(
        preferences.deleted_devices(),
        std::collections::BTreeMap::from([(moved_id.clone(), false)])
    );
    assert!(!preferences.mapped(&original_id));
    assert!(preferences.mapped(&moved_id));
    assert!(adopted.mapped);
    assert!(adopted.receiver_present());
    assert_eq!(adopted.peripheral_link, WirelessPeripheralLink::Unconfirmed);
    assert_eq!(
        adopted.reading_availability,
        WirelessReadingAvailability::Cached
    );
    assert_eq!(adopted.sample, Some(sample));
    assert!(!adopted.published);
    assert!(publisher.readings().is_empty());
    assert_eq!(publisher.withdrawals(), vec![original_id]);
}
