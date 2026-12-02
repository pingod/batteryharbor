import Foundation
import IOKit.hid
import XCTest
@testable import BatteryHarborCore

final class ReceiverPollingReplayTests: XCTestCase {
    private let standardRead: ReplayReceiverChannel.Operation = .getFeature(0x0b, 2)

    private func source(_ enumerate: @escaping () -> [ReceiverEndpoint]) -> ReceiverSource {
        ReceiverSource(enumerate: enumerate, inputAccess: { kIOHIDAccessTypeGranted })
    }

    private func row(for receiver: ReceiverEndpoint, in engine: BatteryEngine) -> WirelessRow? {
        engine.snapshot.first { $0.physical == receiver.info.physicalID }
    }

    private func standardReceiver(_ channel: ReplayReceiverChannel) -> ReceiverEndpoint {
        // The same single-byte Battery Strength field as in the standard-HID replays.
        let descriptor = Data([0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x06, 0x06, 0x00,
                               0x85, 0x0b, 0x75, 0x08, 0x95, 1, 0x15, 0, 0x26, 100, 0,
                               0x09, 0x20, 0xb1, 0x02, 0xc0])
        let elements = [HIDElementInfo(usagePage: 0x0006, usage: 0x0020, reportID: 0x0b,
                                       logicalMaximum: 100)]
        return ReceiverEndpoint(info: HIDDeviceInfo(vendorID: 0x1234, productID: 0x5678, product: "Fixture dongle",
                                                    usagePage: 0xff00, usage: 1, locationID: 10,
                                                    reportDescriptor: descriptor,
                                                    batteryElements: elements), makeChannel: { channel })
    }

    private func logitechReceiver(_ channel: ReplayReceiverChannel, productID: UInt16 = 0xc52b,
                                  locationID: UInt32 = 20) -> ReceiverEndpoint {
        // HID++ receiver with the six-byte short Output collection.
        let descriptor = Data([0x06, 0x00, 0xff, 0x09, 1, 0xa1, 1, 0x85, 0x10,
                               0x75, 8, 0x95, 6, 0x09, 1, 0x91, 2, 0xc0])
        return ReceiverEndpoint(info: HIDDeviceInfo(vendorID: 0x046d, productID: productID, product: nil,
                                                    usagePage: 0xff00, usage: 1, locationID: locationID,
                                                    reportDescriptor: descriptor), makeChannel: { channel })
    }

    private func yjxReceiver(_ channel: ReplayReceiverChannel) throws -> ReceiverEndpoint {
        // Confirmed receiver descriptor from ProtocolTests.testYJX, not just its shared VID/PID.
        let descriptor = try XCTUnwrap(Data(base64Encoded: "BQEJAqEBCQGhAIUFBQkZASkQFQAlAZUQdQGBAgUBCTAJMRYBgCb/f5UCdRCBBgk4FYElf5UBdQiBBgUMCjgClQGBBsDABQEJBqEBhQKVcHUBFQAlAQUHGQAq/wCBAsAFDAkBoQGFAxkBKv8DFQEm/wOVAXUQgQDABQEJgKEBhQQZgSmDFQAlAZUDdQGBApUFgQHABqv/CQChAYWrFQAm/wAZACr/AJU9dQiBAhkAKv8AlT11CJECwAYB/wkQoQGF8BUAJv8AGQEpCJU/dQiBAhkBKQiRAsA="))
        return ReceiverEndpoint(info: HIDDeviceInfo(vendorID: 0xa8a5, productID: 0x2255, product: "USB Receiver",
                                                    usagePage: 1, usage: 2, locationID: 30,
                                                    reportDescriptor: descriptor), makeChannel: { channel })
    }

    func testSilentLogitechYieldsAndResumesBeforeBackingOff() throws {
        let clock = ReplayReceiverClock()
        let silentChannel = ReplayReceiverChannel()
        let healthyChannel = ReplayReceiverChannel()
        let logitech = logitechReceiver(silentChannel)
        let healthy = standardReceiver(healthyChannel)
        let logitechID = logitech.info.physicalID
        let healthyID = healthy.info.physicalID
        XCTAssertLessThan(logitechID, healthyID)

        var contacts: [String] = []
        var healthyPercent: UInt8 = 73
        healthyChannel.featureReadResponse = { _, _ in
            contacts.append(healthyID)
            return Data([0x0b, healthyPercent])
        }
        silentChannel.outputResponse = { _, _, timeout in
            contacts.append(logitechID)
            clock.advance(timeout)
            return nil
        }
        var receivers = [healthy]
        let engine = makeReplayEngine(source: source { receivers }, clock: clock.receiverClock)
        engine.pollOnce()
        let previous = try XCTUnwrap(row(for: healthy, in: engine)?.sample)
        XCTAssertEqual(previous.percent, 73)
        XCTAssertEqual(healthyChannel.operations, [standardRead])

        // Kick puts the new dongle and the existing healthy receiver due on the same tick.
        contacts.removeAll()
        receivers.append(logitech)
        healthyPercent = 64
        clock.advance(1)
        engine.kick()

        var lastExchangeEnd = clock.uptime
        func pollSlots() -> [UInt8] {
            let start = clock.uptime
            let firstOperation = silentChannel.operations.count
            engine.pollOnce()
            let operations = silentChannel.operations.dropFirst(firstOperation)
            if !operations.isEmpty { lastExchangeEnd = clock.uptime }
            var protocolWait: TimeInterval = 0
            let slots = operations.compactMap { operation -> UInt8? in
                guard case let .output(reportID, payload, timeout) = operation else {
                    XCTFail("Expected a HID++ Output report")
                    return nil
                }
                XCTAssertEqual(reportID, 0x10)
                protocolWait += timeout
                return payload.first
            }
            XCTAssertEqual(clock.uptime - start, protocolWait, accuracy: 0.001)
            XCTAssertLessThanOrEqual(protocolWait, 2.01, "A silent receiver must not overrun the pass budget")
            return slots
        }

        let firstPass = pollSlots()
        XCTAssertEqual(contacts.first, logitechID, "Logitech must go first when due times tie")
        XCTAssertFalse(firstPass.isEmpty)
        XCTAssertFalse(firstPass.contains(6), "The slow sweep should yield with slots left to probe")

        clock.advance(1)
        var resumedPasses = [pollSlots()]
        let updated = try XCTUnwrap(row(for: healthy, in: engine)?.sample)
        XCTAssertEqual(updated.percent, 64, "The competing receiver must update by the next tick")
        XCTAssertGreaterThan(updated.updated, previous.updated)
        XCTAssertEqual(healthyChannel.operations, [standardRead, standardRead])

        for _ in 0..<6 {
            clock.advance(1)
            resumedPasses.append(pollSlots())
        }
        let resumedSlots = resumedPasses.flatMap { $0 }
        XCTAssertTrue(resumedSlots.contains(6), "A resumed sweep must actually send a high-slot probe")
        XCTAssertTrue(resumedPasses.contains { ($0.first ?? 0) > 1 }, "Continuation must not always restart at slot 1")
        XCTAssertEqual(Set(firstPass + resumedSlots), Set(UInt8(1)...UInt8(6)))
        XCTAssertFalse(engine.snapshot.contains { $0.physical == logitechID && $0.sample != nil })

        // A completed empty sweep earns the first failure's normal delay, not a tight loop
        // or the longer delay that would follow counting every yielded slice as a failure.
        let retryAt = lastExchangeEnd + ReportPolicy.retryDelay
        clock.advance(1)
        XCTAssertTrue(pollSlots().isEmpty, "A completed sweep must not restart on the next tick")
        clock.advance(max(0, retryAt - 5 - clock.uptime))
        XCTAssertTrue(pollSlots().isEmpty, "A complete silent sweep must back off before retrying")
        clock.advance(max(0, retryAt + 5 - clock.uptime))
        XCTAssertFalse(pollSlots().isEmpty, "A complete silent sweep must retry after the initial backoff")
        XCTAssertEqual(healthyChannel.operations, [standardRead, standardRead])
    }

    func testDeferredReceiverKeepsItsTurnWhenItCouldNotStartAProbe() {
        let clock = ReplayReceiverClock()
        let a = ReplayReceiverChannel(), b = ReplayReceiverChannel()
        let first = logitechReceiver(a, locationID: 20), second = logitechReceiver(b, locationID: 30)
        let defaults = MemoryPreferenceValues()
        let known = Dictionary(uniqueKeysWithValues: [first, second].map { receiver in
            let physical = receiver.info.physicalID
            return ("\(Preferences.identityPrefix)\(physical).1", ["physical": physical, "name": "Fixture mouse", "category": "Mouse"])
        })
        defaults.set(known, forKey: Preferences.knownKey)
        for channel in [a, b] { channel.outputResponse = { _, _, timeout in clock.advance(timeout); return nil } }
        let engine = makeReplayEngine(source: source { [first, second] }, defaults: defaults, clock: clock.receiverClock)

        engine.pollOnce()
        XCTAssertFalse(a.operations.isEmpty)
        XCTAssertTrue(b.operations.isEmpty, "Neither of the second receiver's verified exchanges fits")
        let firstCount = a.operations.count
        clock.advance(1)
        engine.pollOnce()
        XCTAssertFalse(b.operations.isEmpty, "Not being served must not reorder this job behind its peer")
        XCTAssertEqual(a.operations.count, firstCount, "The second receiver gets the full window this time")
    }

    func testG304FallsBackAfterAnExplicitRejectionAndAKickStillScansAllSlots() {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = logitechReceiver(channel, productID: 0xc53f)
        let engine = makeReplayEngine(source: source { [receiver] }, clock: clock.receiverClock)
        var rootFeatures = [UInt16]()
        var visitedSlots = Set<UInt8>()
        channel.outputResponse = { _, payload, _ in
            let bytes = [UInt8](payload)
            guard bytes.count == 6 else { XCTFail("Bad synthetic HID++ query"); return nil }
            let slot = bytes[0], index = bytes[1], function = bytes[2]
            visitedSlots.insert(slot)
            let error = (UInt32(0x10), Data([0x10, slot, 0x8f, index, function, 0x08, 0]))
            guard slot == 1 else { return error }
            if index == 0 {
                let feature = UInt16(bytes[3]) << 8 | UInt16(bytes[4])
                rootFeatures.append(feature)
                if feature == 0x1000 { return (0x10, Data([0x10, slot, 0, function, 5, 0, 0])) }
                return error  // Unified Battery and optional name metadata may be rejected.
            }
            if index == 5 { return (0x10, Data([0x10, slot, index, function, 78, 0, 0])) }
            XCTFail("Unexpected feature index \(index)")
            return nil
        }
        engine.refresh(identity: "\(Preferences.identityPrefix)\(receiver.info.physicalID).1")
        engine.kick()
        engine.pollOnce()

        XCTAssertEqual(Array(rootFeatures.prefix(2)), [0x1004, 0x1000])
        XCTAssertEqual(engine.snapshot.first?.sample?.percent, 78)
        XCTAssertEqual(visitedSlots, Set(UInt8(1)...UInt8(6)), "A full refresh subsumes a queued slot refresh")
    }

    func testSynchronousFeatureFailureBacksOffEvenWhenItExceedsTheBudget() {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = standardReceiver(channel)
        channel.featureReadResponse = { _, _ in clock.advance(2.5); return nil }
        let engine = makeReplayEngine(source: source { [receiver] }, clock: clock.receiverClock)

        engine.pollOnce()
        XCTAssertEqual(channel.operations, [standardRead])
        clock.advance(1)
        engine.pollOnce()
        XCTAssertEqual(channel.operations, [standardRead])
        clock.advance(ReportPolicy.retryDelay)
        engine.pollOnce()
        XCTAssertEqual(channel.operations, [standardRead, standardRead])
    }

    func testRepeatedDriverOverrunsDoNotImmediatelyRestartADeferredHIDPPExchange() {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = logitechReceiver(channel)
        channel.outputResponse = { _, _, _ in clock.advance(1.01); return nil }
        let engine = makeReplayEngine(source: source { [receiver] }, clock: clock.receiverClock)
        engine.pollOnce()
        XCTAssertEqual(channel.operations.count, 2)
        clock.advance(1)
        engine.pollOnce()
        XCTAssertEqual(channel.operations.count, 2)
        clock.advance(ReportPolicy.retryDelay)
        engine.pollOnce()
        XCTAssertGreaterThan(channel.operations.count, 2, "The sweep can resume after the driver delay")
    }

    func testYJXReplyAndPushUpdateWithoutRescanningOrRereading() throws {
        for replyID: UInt32 in [0xf0, 0xab] { try assertYJXReplyAndPush(replyID: replyID) }
    }

    private func assertYJXReplyAndPush(replyID: UInt32) throws {
        let clock = ReplayReceiverClock()
        let yjxChannel = ReplayReceiverChannel()
        let healthyChannel = ReplayReceiverChannel()
        let yjx = try yjxReceiver(yjxChannel)
        let healthy = standardReceiver(healthyChannel)
        let defaults = MemoryPreferenceValues()
        let publisher = ReplayPowerSources()
        let yjxIdentity = "\(Preferences.identityPrefix)\(yjx.info.physicalID).0"
        ReceiverPreferences(defaults: defaults).setMapped(yjxIdentity, true)
        healthyChannel.featureReadResponse = { _, _ in Data([0x0b, 73]) }
        yjxChannel.outputResponse = { reportID, payload, _ in
            guard reportID == 0xf0 else {
                XCTFail("Expected the YJX Output report 0xf0")
                return nil
            }
            if payload == YJX.onlineQuery() {
                return (0xf0, replyID == 0xf0 ? Data([0xf0, 0xed, 1]) : Data([0xed, 1]))
            }
            if payload == YJX.batteryQuery() {
                // Replay a bare F0 payload and a reply with its native AB prefix.
                let body: [UInt8] = [0x30, 0, 0, 0, 0, 0, 0, 46, 0]
                return (replyID, Data(replyID == 0xab ? [0xab] + body : body))
            }
            XCTFail("Unexpected YJX query")
            return nil
        }
        let engine = makeReplayEngine(source: source { [yjx, healthy] }, defaults: defaults,
                                      publisher: publisher, clock: clock.receiverClock)

        engine.pollOnce()
        let active = BatteryReading(percent: 46, charging: false, full: false)
        XCTAssertEqual(row(for: yjx, in: engine)?.sample, DeviceSample(reading: active, at: clock.date))
        XCTAssertEqual(publisher.readings[yjxIdentity], active)
        let healthySample = try XCTUnwrap(row(for: healthy, in: engine)?.sample)
        let yjxQueries = yjxChannel.operations
        XCTAssertEqual(yjxQueries.count, 2, "One online query and one battery query")
        XCTAssertEqual(engine.scanCount, 1)

        // Stay inside the normal enumeration interval. A reply delivered via exchange also
        // invokes the listener in the fake, just like a reply seen by the real channel.
        for _ in 0..<2 {
            clock.advance(1)
            engine.pollOnce()
        }
        XCTAssertEqual(engine.scanCount, 1)
        XCTAssertEqual(yjxChannel.operations, yjxQueries)
        XCTAssertEqual(healthyChannel.operations, [standardRead])

        clock.advance(1)
        yjxChannel.push(reportID: 0xab, data: Data([0xab, 0x30, 0, 0, 0, 0, 0, 0, 59, 1]))
        engine.pollOnce()
        let pushed = BatteryReading(percent: 59, charging: true, full: false)
        let pushedSample = DeviceSample(reading: pushed, at: clock.date)
        XCTAssertEqual(row(for: yjx, in: engine)?.sample, pushedSample)
        XCTAssertEqual(publisher.readings[yjxIdentity], pushed)

        for _ in 0..<3 {
            clock.advance(1)
            engine.pollOnce()
        }
        XCTAssertEqual(engine.scanCount, 1)
        XCTAssertEqual(yjxChannel.operations, yjxQueries)
        XCTAssertEqual(healthyChannel.operations, [standardRead])
        XCTAssertEqual(row(for: healthy, in: engine)?.sample, healthySample)
        XCTAssertEqual(row(for: yjx, in: engine)?.sample, pushedSample)
        XCTAssertEqual(publisher.readings[yjxIdentity], pushed)
    }

    func testRefreshRequestedDuringTheSameReceiversQueryRunsOnNextTick() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = standardReceiver(channel)
        channel.featureReadResponse = { _, _ in Data([0x0b, 73]) }
        let engine = makeReplayEngine(source: source { [receiver] }, clock: clock.receiverClock)
        engine.pollOnce()
        let identity = try XCTUnwrap(engine.snapshot.first?.id)
        let timestamp = try XCTUnwrap(engine.snapshot.first?.sample?.updated)

        var nextPercent: UInt8 = 72
        channel.featureReadResponse = { [weak engine] _, _ in
            let percent = nextPercent
            if percent == 72 {
                nextPercent = 71
                engine?.refresh(identity: identity)
            }
            return Data([0x0b, percent])
        }
        engine.refresh(identity: identity)
        clock.uptime += 1
        engine.pollOnce()
        XCTAssertEqual(channel.operations, [standardRead, standardRead])
        XCTAssertEqual(engine.snapshot.first?.sample?.percent, 72)

        clock.uptime += 1
        engine.pollOnce()
        let expectedReads = [standardRead, standardRead, standardRead]
        XCTAssertEqual(channel.operations, expectedReads, "The in-flight request belongs to the next tick")
        XCTAssertEqual(engine.snapshot.first?.sample?.percent, 71)
        XCTAssertEqual(engine.snapshot.first?.sample?.updated, timestamp)
        XCTAssertEqual(engine.scanCount, 1)

        // The successful replies share a wall timestamp. Neither should schedule a failure retry.
        clock.advance(ReportPolicy.maxRetryDelay + 1)
        engine.pollOnce()
        XCTAssertEqual(channel.operations, expectedReads)
    }

    func testWallClockJumpsDoNotAdvanceQueryDeadlines() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = standardReceiver(channel)
        channel.featureReadResponse = { _, _ in Data([0x0b, 73]) }
        let engine = makeReplayEngine(source: source { [receiver] }, clock: clock.receiverClock)
        engine.pollOnce()
        let original = try XCTUnwrap(engine.snapshot.first?.sample)
        let uptime = clock.uptime

        for jump in [86_400.0, -86_400.0] {
            clock.date = original.updated.addingTimeInterval(jump)
            engine.pollOnce()
            XCTAssertEqual(clock.uptime, uptime)
            XCTAssertEqual(channel.operations, [standardRead], "A wall-clock jump of \(jump)s must not request a read")
            XCTAssertEqual(engine.snapshot.first?.sample, original)
        }

        // Advancing only uptime past a full interval plus any allowed jitter does make it due.
        clock.uptime += 2 * ReportPolicy.defaultInterval + 1
        channel.featureReadResponse = { _, _ in Data([0x0b, 64]) }
        engine.pollOnce()
        XCTAssertEqual(channel.operations, [standardRead, standardRead])
        XCTAssertEqual(engine.snapshot.first?.sample?.percent, 64)
        XCTAssertEqual(engine.snapshot.first?.sample?.updated, clock.date)
    }
}
