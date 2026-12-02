import Foundation
import IOKit.hid
import XCTest
@testable import BatteryHarborCore

final class ReceiverStateReplayTests: XCTestCase {
    private enum CompxReply {
        case timeout
        case offline
        case online(level: UInt8?)
    }

    private func a9ProInfo(locationID: UInt32 = 0x03110000, hasReport8: Bool = true) -> HIDDeviceInfo {
        // The A9 Pro's primary usage is 0xff05, but its Compx collection is 0xff02/2.
        // Keep only the relevant layout: report 8 is 16 bytes each way, excluding the ID.
        var descriptor: [UInt8] = [0x06, 0x05, 0xff, 0x09, 1, 0xa1, 1,
                                   0x85, 9, 0x15, 0, 0x26, 0xff, 0, 0x75, 8, 0x95, 1, 0x09, 1, 0x81, 2, 0xc0]
        if hasReport8 {
            descriptor += [0x06, 0x02, 0xff, 0x09, 2, 0xa1, 1, 0x85, 8, 0x75, 8, 0x95, 16,
                           0x19, 1, 0x29, 16, 0x81, 2, 0x19, 1, 0x29, 16, 0x91, 2, 0xc0]
        }
        return HIDDeviceInfo(vendorID: 0x373b, productID: 0x11d9, product: "ATK A9 Pro 8K Dongle",
                             usagePage: 0xff05, usage: 1, locationID: locationID, reportDescriptor: Data(descriptor))
    }

    private func a9Pro(_ channel: ReplayReceiverChannel, locationID: UInt32 = 0x03110000) -> ReceiverEndpoint {
        ReceiverEndpoint(info: a9ProInfo(locationID: locationID)) { channel }
    }

    private func identity(of receiver: ReceiverEndpoint) -> String {
        "\(Preferences.identityPrefix)\(receiver.info.physicalID).0"
    }

    private func grantedSource(_ enumerate: @escaping () -> [ReceiverEndpoint]) -> ReceiverSource {
        ReceiverSource(enumerate: enumerate, inputAccess: { kIOHIDAccessTypeGranted })
    }

    private func script(_ channel: ReplayReceiverChannel, clock: ReplayReceiverClock,
                        reply: @escaping () -> CompxReply) {
        channel.outputResponse = { reportID, payload, timeout in
            guard reportID == 8, let command = payload.first,
                  let query = Compx.query(command: command), payload == query else {
                XCTFail("Expected a read-only Compx report 8 query")
                return nil
            }
            let value: UInt8
            switch (reply(), command) {
            case (.timeout, 3), (.online(.none), 4):
                clock.advance(timeout)
                return nil
            case (.offline, 3): value = 0
            case (.online(_), 3): value = 1
            case let (.online(.some(level)), 4): value = level
            default:
                XCTFail("Unexpected Compx command \(command) for this replay step")
                return nil
            }
            // Same report-ID-prefixed reply and checksum layout as ProtocolTests.testCompx.
            var frame = [UInt8](repeating: 0, count: 17)
            frame[0] = 8
            frame[1] = command
            frame[5] = command == 3 ? 1 : 2
            frame[6] = value
            frame[16] = 0x55 &- frame.prefix(16).reduce(0, &+)
            return (8, Data(frame))
        }
    }

    private func assertCommands(_ expected: [UInt8], on channel: ReplayReceiverChannel, startingAt: Int = 0,
                                file: StaticString = #filePath, line: UInt = #line) {
        let commands = channel.operations.dropFirst(startingAt).map { operation -> UInt8? in
            guard case let .output(reportID, payload, _) = operation, reportID == 8 else { return nil }
            return payload.first
        }
        XCTAssertEqual(commands, expected.map { Optional($0) }, file: file, line: line)
    }

    private func row(in engine: BatteryEngine, identity: String,
                     file: StaticString = #filePath, line: UInt = #line) throws -> WirelessRow {
        let rows = engine.snapshot
        XCTAssertEqual(rows.map(\.id), [identity], file: file, line: line)
        return try XCTUnwrap(rows.first { $0.id == identity }, file: file, line: line)
    }

    func testADeferredBatteryQueryDoesNotTurnCachedValueIntoCurrent() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = a9Pro(channel)
        let id = identity(of: receiver)
        let publisher = ReplayPowerSources()
        let defaults = MemoryPreferenceValues()
        ReceiverPreferences(defaults: defaults).setMapped(id, true)
        var reply = CompxReply.online(level: 85)
        script(channel, clock: clock) { reply }
        let engine = makeReplayEngine(source: grantedSource { [receiver] }, defaults: defaults,
                                      publisher: publisher, clock: clock.receiverClock)
        engine.pollOnce()
        let original = try row(in: engine, identity: id)
        XCTAssertEqual(original.readingAvailability, .current)
        reply = .timeout
        clock.advance(1)
        engine.refresh(identity: id)
        engine.pollOnce()
        XCTAssertEqual(engine.snapshot.first?.readingAvailability, .cached)

        // A valid link response at the end of a stalled driver call leaves too little
        // budget for a complete battery transaction. The prior result still applies.
        reply = .online(level: nil)
        let respond = try XCTUnwrap(channel.outputResponse)
        channel.outputResponse = { reportID, payload, timeout in
            if payload.first == 3 { clock.advance(1.9) }
            return respond(reportID, payload, timeout)
        }
        clock.advance(1)
        engine.refresh(identity: id)
        engine.pollOnce()
        let after = try row(in: engine, identity: id)
        XCTAssertEqual(after.peripheralLink, .online)
        XCTAssertEqual(after.readingAvailability, .cached)
        XCTAssertEqual(after.readIssue, .noResponse)
        XCTAssertEqual(after.sample, original.sample)
        XCTAssertTrue(after.published)
    }

    func testBusyInterfaceDoesNotRepublishAnOldCacheAfterASilentRecovery() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = a9Pro(channel)
        let id = identity(of: receiver)
        let publisher = ReplayPowerSources()
        let defaults = MemoryPreferenceValues()
        ReceiverPreferences(defaults: defaults).setMapped(id, true)
        var reply = CompxReply.online(level: 85)
        script(channel, clock: clock) { reply }
        let engine = makeReplayEngine(source: grantedSource { [receiver] }, defaults: defaults,
                                      publisher: publisher, clock: clock.receiverClock)
        engine.pollOnce()
        let before = try row(in: engine, identity: id)
        XCTAssertTrue(before.published)

        channel.openError = kIOReturnBusy
        clock.advance(1)
        engine.refresh(identity: id)
        engine.pollOnce()
        XCTAssertEqual(engine.snapshot.first?.readIssue, .interfaceUnavailable)
        XCTAssertEqual(engine.snapshot.first?.published, false)
        XCTAssertEqual(publisher.withdrawals, [id])

        channel.openError = kIOReturnSuccess
        reply = .timeout
        clock.advance(1)
        engine.refresh(identity: id)
        engine.pollOnce()
        let recovered = try row(in: engine, identity: id)
        XCTAssertEqual(recovered.readIssue, .noResponse)
        XCTAssertEqual(recovered.sample, before.sample)
        XCTAssertEqual(recovered.readingAvailability, .cached)
        XCTAssertFalse(recovered.published)
        XCTAssertTrue(publisher.readings.isEmpty)
    }

    func testSameAddressReplacementNeedsANewBatteryResponse() throws {
        let clock = ReplayReceiverClock()
        let previous = ReplayReceiverChannel(), next = ReplayReceiverChannel()
        script(previous, clock: clock) { .online(level: 85) }
        script(next, clock: clock) { .timeout }
        let info = a9ProInfo()
        var endpoint = ReceiverEndpoint(info: info, generation: 1) { previous }
        let id = identity(of: endpoint)
        let defaults = MemoryPreferenceValues()
        let publisher = ReplayPowerSources()
        ReceiverPreferences(defaults: defaults).setMapped(id, true)
        let engine = makeReplayEngine(source: grantedSource { [endpoint] }, defaults: defaults,
                                      publisher: publisher, clock: clock.receiverClock)
        engine.pollOnce()
        let before = try row(in: engine, identity: id)
        XCTAssertTrue(before.published)

        endpoint = ReceiverEndpoint(info: info, generation: 2) { next }
        clock.advance(BatteryEngine.enumerateInterval)
        engine.pollOnce()
        let after = try row(in: engine, identity: id)
        XCTAssertTrue(after.receiverPresent, "No intervening scan saw the receiver absent")
        XCTAssertEqual(after.peripheralLink, .unconfirmed)
        XCTAssertEqual(after.readingAvailability, .cached)
        XCTAssertEqual(after.sample, before.sample)
        XCTAssertTrue(after.mapped)
        XCTAssertFalse(after.published)
        XCTAssertEqual(publisher.withdrawals, [id])
        assertCommands([3], on: next)
    }

    func testCompxExplicitOfflineWithdrawsUntilANewBatteryReading() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = a9Pro(channel)
        let id = identity(of: receiver)
        let defaults = MemoryPreferenceValues()
        let preferences = ReceiverPreferences(defaults: defaults)
        let publisher = ReplayPowerSources()
        preferences.setMapped(id, true)
        var reply = CompxReply.online(level: 85)
        script(channel, clock: clock) { reply }
        XCTAssertEqual(ReceiverTable.kind(for: receiver.info), .compx)
        let engine = makeReplayEngine(source: grantedSource { [receiver] }, defaults: defaults,
                                      publisher: publisher, clock: clock.receiverClock)

        engine.pollOnce()
        assertCommands([3, 4], on: channel)
        let initial = try row(in: engine, identity: id)
        let reading = BatteryReading(percent: 85, charging: false)
        let sample = DeviceSample(reading: reading, at: clock.date)
        XCTAssertTrue(initial.receiverPresent)
        XCTAssertTrue(initial.connected)
        XCTAssertEqual(initial.peripheralLink, .online)
        XCTAssertEqual(initial.readingAvailability, .current)
        XCTAssertNil(initial.readIssue)
        XCTAssertEqual(initial.sample, sample)
        XCTAssertEqual(initial.sampledSince, sample.updated)
        XCTAssertTrue(initial.mapped)
        XCTAssertTrue(initial.published)
        XCTAssertEqual(publisher.readings, [id: reading])
        XCTAssertTrue(publisher.withdrawals.isEmpty)

        func refresh(_ next: CompxReply, expecting commands: [UInt8],
                     file: StaticString = #filePath, line: UInt = #line) throws -> WirelessRow {
            reply = next
            clock.advance(1)
            let start = channel.operations.count
            engine.refresh(identity: id)
            engine.pollOnce()
            assertCommands(commands, on: channel, startingAt: start, file: file, line: line)
            return try row(in: engine, identity: id, file: file, line: line)
        }

        func assertCached(_ row: WirelessRow, stillPublished: Bool,
                          file: StaticString = #filePath, line: UInt = #line) {
            XCTAssertTrue(row.receiverPresent, file: file, line: line)
            XCTAssertTrue(row.connected, file: file, line: line)
            XCTAssertEqual(row.readingAvailability, .cached, file: file, line: line)
            XCTAssertEqual(row.sample, sample, "A failed read must not change the sample or its timestamp", file: file, line: line)
            XCTAssertTrue(row.mapped, file: file, line: line)
            XCTAssertTrue(preferences.mapped(id), file: file, line: line)
            XCTAssertEqual(row.published, stillPublished, file: file, line: line)
            XCTAssertEqual(publisher.readings, stillPublished ? [id: reading] : [:], file: file, line: line)
            XCTAssertEqual(publisher.withdrawals, stillPublished ? [] : [id], file: file, line: line)
        }

        let silent = try refresh(.timeout, expecting: [3])
        XCTAssertEqual(silent.peripheralLink, .unconfirmed)
        XCTAssertEqual(silent.readIssue, .noResponse)
        assertCached(silent, stillPublished: true)

        let offline = try refresh(.offline, expecting: [3])
        XCTAssertEqual(offline.peripheralLink, .offline)
        assertCached(offline, stillPublished: false)

        let silentAfterOffline = try refresh(.timeout, expecting: [3])
        XCTAssertEqual(silentAfterOffline.peripheralLink, .offline)
        XCTAssertEqual(silentAfterOffline.readIssue, .noResponse)
        assertCached(silentAfterOffline, stillPublished: false)

        let onlineWithoutLevel = try refresh(.online(level: nil), expecting: [3, 4])
        XCTAssertEqual(onlineWithoutLevel.peripheralLink, .online)
        XCTAssertEqual(onlineWithoutLevel.readIssue, .noBatteryLevel)
        assertCached(onlineWithoutLevel, stillPublished: false)

        let recovered = try refresh(.online(level: 62), expecting: [3, 4])
        let updated = BatteryReading(percent: 62, charging: false)
        XCTAssertTrue(recovered.receiverPresent)
        XCTAssertEqual(recovered.peripheralLink, .online)
        XCTAssertEqual(recovered.readingAvailability, .current)
        XCTAssertNil(recovered.readIssue)
        XCTAssertEqual(recovered.sample, DeviceSample(reading: updated, at: clock.date))
        XCTAssertEqual(recovered.sampledSince, clock.date)
        XCTAssertNotEqual(recovered.sampledSince, initial.sampledSince)
        XCTAssertTrue(recovered.mapped)
        XCTAssertTrue(recovered.published)
        XCTAssertEqual(publisher.readings, [id: updated])
        XCTAssertEqual(publisher.withdrawals, [id])
    }

    func testUnplugThenSilentReplugDoesNotRepublishCachedLevel() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = a9Pro(channel)
        let id = identity(of: receiver)
        let defaults = MemoryPreferenceValues()
        let publisher = ReplayPowerSources()
        ReceiverPreferences(defaults: defaults).setMapped(id, true)
        script(channel, clock: clock) { .online(level: 85) }
        var plugged = [receiver]
        let engine = makeReplayEngine(source: grantedSource { plugged }, defaults: defaults,
                                      publisher: publisher, clock: clock.receiverClock)
        engine.pollOnce()
        let initial = try row(in: engine, identity: id)
        let sample = try XCTUnwrap(initial.sample)
        XCTAssertTrue(initial.published)
        XCTAssertEqual(publisher.readings[id]?.percent, 85)

        plugged = []
        clock.advance(1)
        engine.kick()
        engine.pollOnce()
        let unplugged = try row(in: engine, identity: id)
        XCTAssertFalse(unplugged.receiverPresent)
        XCTAssertFalse(unplugged.connected)
        XCTAssertEqual(unplugged.peripheralLink, .unconfirmed)
        XCTAssertEqual(unplugged.readingAvailability, .cached)
        XCTAssertEqual(unplugged.sample, sample)
        XCTAssertTrue(unplugged.mapped)
        XCTAssertFalse(unplugged.published)
        XCTAssertTrue(publisher.readings.isEmpty)
        XCTAssertEqual(publisher.withdrawals, [id])

        let repluggedChannel = ReplayReceiverChannel()
        script(repluggedChannel, clock: clock) { .timeout }
        plugged = [a9Pro(repluggedChannel)]
        clock.advance(1)
        engine.kick()
        engine.pollOnce()
        assertCommands([3], on: repluggedChannel)
        let replugged = try row(in: engine, identity: id)
        XCTAssertTrue(replugged.receiverPresent)
        XCTAssertTrue(replugged.connected)
        XCTAssertEqual(replugged.peripheralLink, .unconfirmed)
        XCTAssertEqual(replugged.readingAvailability, .cached)
        XCTAssertEqual(replugged.readIssue, .noResponse)
        XCTAssertEqual(replugged.sample, sample)
        XCTAssertTrue(replugged.mapped)
        XCTAssertFalse(replugged.published)
        XCTAssertTrue(publisher.readings.isEmpty)
        XCTAssertEqual(publisher.withdrawals, [id], "The replug must not even transiently republish the cached level")
    }

    func testInputMonitoringDenialIsDifferentFromABusyInterface() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = a9Pro(channel)
        let id = identity(of: receiver)
        var access: IOHIDAccessType = kIOHIDAccessTypeDenied
        channel.openError = kIOReturnNotPermitted
        let engine = makeReplayEngine(source: ReceiverSource(enumerate: { [receiver] }, inputAccess: { access }),
                                      clock: clock.receiverClock)

        engine.pollOnce()
        let denied = try row(in: engine, identity: id)
        XCTAssertTrue(engine.needsInputMonitoring)
        XCTAssertTrue(denied.receiverPresent)
        XCTAssertEqual(denied.peripheralLink, .unconfirmed)
        XCTAssertEqual(denied.readingAvailability, .unavailable)
        XCTAssertEqual(denied.readIssue, .inputMonitoringDenied)
        XCTAssertNil(denied.sample)
        XCTAssertTrue(channel.operations.isEmpty)

        access = kIOHIDAccessTypeGranted
        channel.openError = kIOReturnBusy
        let priorOpenCount = channel.openCount
        clock.advance(1)
        engine.kick()
        engine.pollOnce()
        let busy = try row(in: engine, identity: id)
        XCTAssertFalse(engine.needsInputMonitoring)
        XCTAssertTrue(busy.receiverPresent)
        XCTAssertEqual(busy.peripheralLink, .unconfirmed)
        XCTAssertEqual(busy.readingAvailability, .unavailable)
        XCTAssertEqual(busy.readIssue, .interfaceUnavailable)
        XCTAssertNil(busy.sample)
        XCTAssertEqual(channel.openCount, priorOpenCount + 1)
        XCTAssertTrue(channel.operations.isEmpty)
    }

    func testUnsupportedReceiverDoesNotCreateAChannel() throws {
        // A familiar VID/PID alone is not sufficient to use the Compx protocol.
        let info = a9ProInfo(hasReport8: false)
        XCTAssertEqual(ReceiverTable.kind(for: info), .none)
        let receiver = ReceiverEndpoint(info: info) {
            XCTFail("An unsupported receiver must not create a channel")
            return ReplayReceiverChannel()
        }
        let engine = makeReplayEngine(source: grantedSource { [receiver] }, clock: ReplayReceiverClock().receiverClock)

        engine.pollOnce()

        let unsupported = try row(in: engine, identity: identity(of: receiver))
        XCTAssertTrue(unsupported.receiverPresent)
        XCTAssertTrue(unsupported.connected)
        XCTAssertFalse(unsupported.selectable)
        XCTAssertEqual(unsupported.peripheralLink, .unconfirmed)
        XCTAssertEqual(unsupported.readingAvailability, .unavailable)
        XCTAssertEqual(unsupported.readIssue, .unsupportedProtocol)
        XCTAssertNil(unsupported.sample)
        XCTAssertFalse(engine.needsInputMonitoring)
    }

    func testMovingUSBPortsMigratesDevicePreferencesAndCachedReading() throws {
        let clock = ReplayReceiverClock()
        let defaults = MemoryPreferenceValues()
        let preferences = ReceiverPreferences(defaults: defaults)
        let publisher = ReplayPowerSources()
        let oldChannel = ReplayReceiverChannel()
        let original = a9Pro(oldChannel)
        let originalID = identity(of: original)
        preferences.setMapped(originalID, true)
        script(oldChannel, clock: clock) { .online(level: 85) }
        var plugged = [original]
        let engine = makeReplayEngine(source: grantedSource { plugged }, defaults: defaults,
                                      publisher: publisher, clock: clock.receiverClock)
        engine.pollOnce()
        let initial = try row(in: engine, identity: originalID)
        let sample = try XCTUnwrap(initial.sample)
        XCTAssertTrue(initial.published)

        // Seed the independent preference keys directly; this tests identity adoption, not UI deletion policy.
        preferences.deviceNames = [originalID: "Desk mouse"]
        preferences.deletedDevices = [originalID: false]
        let movedChannel = ReplayReceiverChannel()
        let moved = a9Pro(movedChannel, locationID: 0x03220000)
        let movedID = identity(of: moved)
        XCTAssertNotEqual(movedID, originalID)
        script(movedChannel, clock: clock) { .timeout }
        plugged = [moved]
        clock.advance(1)
        engine.kick()
        engine.pollOnce()

        assertCommands([3], on: movedChannel)
        let adopted = try row(in: engine, identity: movedID)
        XCTAssertEqual(preferences.deviceNames, [movedID: "Desk mouse"])
        XCTAssertEqual(preferences.deletedDevices, [movedID: false])
        XCTAssertFalse(preferences.mapped(originalID))
        XCTAssertTrue(preferences.mapped(movedID))
        XCTAssertTrue(adopted.mapped)
        XCTAssertTrue(adopted.receiverPresent)
        XCTAssertEqual(adopted.peripheralLink, .unconfirmed)
        XCTAssertEqual(adopted.readingAvailability, .cached)
        XCTAssertEqual(adopted.sample, sample)
        XCTAssertFalse(adopted.published)
        XCTAssertTrue(publisher.readings.isEmpty)
        XCTAssertEqual(publisher.withdrawals, [originalID])
    }
}
