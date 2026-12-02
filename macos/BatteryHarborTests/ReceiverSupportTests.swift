import Foundation
import IOKit.hid
import XCTest
@testable import BatteryHarborCore

final class ReceiverSupportTests: XCTestCase {
    // These are fabricated receiver profiles, not a dump from a contributor's machine.
    private let standardDescriptor = Data([0x06, 0, 0xff, 0x09, 1, 0xa1, 1, 0x06, 6, 0,
                                          0x85, 0x0b, 0x75, 8, 0x95, 1, 0x15, 0, 0x26, 100, 0,
                                          0x09, 0x20, 0xb1, 2, 0xc0])
    /// The element tree macOS reports for `standardDescriptor`; the standard-HID path reads
    /// elements rather than parsing the descriptor.
    private let standardElements = [HIDElementInfo(usagePage: 0x0006, usage: 0x0020,
                                                   reportID: 0x0b, logicalMaximum: 100)]
    private let logitechDescriptor = Data([0x06, 0, 0xff, 0x09, 1, 0xa1, 1, 0x85, 0x10,
                                          0x75, 8, 0x95, 6, 0x09, 1, 0x91, 2, 0x09, 1, 0x81, 2, 0xc0])
    private let model = "1234:5678"
    private let fakeLocation: UInt32 = 4_122_334_455

    private func endpoint(vendor: UInt16 = 0x1234, product: UInt16 = 0x5678, descriptor: Data? = nil,
                          name: String = "Fixture dongle: NEVER-EXPORT-USER-NAME", location: UInt32? = nil,
                          transport: String = "USB", interface: Int = 1, usagePage: UInt16 = 0xff00, usage: UInt16 = 1,
                          makeChannel: @escaping () -> any ReceiverChannel = {
                              XCTFail("This HID interface must never be opened")
                              return ReplayReceiverChannel()
                          }) -> ReceiverEndpoint {
        ReceiverEndpoint(info: HIDDeviceInfo(vendorID: vendor, productID: product, product: name, transport: transport,
                                             usagePage: usagePage, usage: usage, locationID: location ?? fakeLocation,
                                             interfaceNumber: interface, reportDescriptor: descriptor ?? standardDescriptor,
                                             batteryElements: descriptor == nil ? standardElements : []),
                         generation: 712_345_678_901, makeChannel: makeChannel)
    }

    private func source(_ endpoints: [ReceiverEndpoint], access: IOHIDAccessType = kIOHIDAccessTypeGranted) -> ReceiverSource {
        ReceiverSource(enumerate: { endpoints }, inputAccess: { access })
    }

    private func object(_ preview: ReceiverSupportPreview) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: preview.json) as? [String: Any])
    }

    func testMetadataOnlyProjectsOneReceiverWithoutOpeningAnything() throws {
        let sentinel = "NEVER-EXPORT-DESCRIPTOR"
        let descriptor = Data([0xfe, UInt8(sentinel.utf8.count), 0x77] + Array(sentinel.utf8))
        let input = source([endpoint(), endpoint(descriptor: descriptor, interface: 2), endpoint(transport: "Bluetooth"),
                            endpoint(vendor: 0x9999, product: 0x9999, name: "NEVER-EXPORT-OTHER-DEVICE")])
        let preview = try ReceiverSupport.preview(vidPid: model, slot: nil, appVersion: "NEVER-EXPORT-PATH", source: input)
        let report = try object(preview)
        XCTAssertEqual(Set(report.keys), ["schemaVersion", "connection", "macOS", "vidPid", "inputMonitoring", "matchedProtocol", "interfaces"])
        XCTAssertEqual(report["schemaVersion"] as? Int, 1)
        XCTAssertEqual(report["connection"] as? String, "usbReceiver")
        XCTAssertEqual(report["vidPid"] as? String, model)
        XCTAssertEqual(report["matchedProtocol"] as? String, "standardHID")
        XCTAssertEqual(report["inputMonitoring"] as? String, "granted")
        let interfaces = try XCTUnwrap(report["interfaces"] as? [[String: Any]])
        XCTAssertEqual(interfaces.count, 2)
        XCTAssertEqual(interfaces.first?["interfaceNumber"] as? Int, 1)
        XCTAssertEqual(interfaces.first?["standardLogicalMaximum"] as? Int, 100)
        let shapes = try XCTUnwrap(interfaces.first?["reports"] as? [[String: Any]])
        XCTAssertEqual(shapes.count, 1)
        XCTAssertEqual(Set(shapes[0].keys), ["direction", "payloadBits", "reportID"])
        XCTAssertEqual(shapes[0]["direction"] as? String, "feature")
        XCTAssertEqual(shapes[0]["reportID"] as? Int, 0x0b)
        XCTAssertEqual(shapes[0]["payloadBits"] as? Int, 8)
        let json = String(decoding: preview.json, as: UTF8.self)
        for secret in ["NEVER-EXPORT-", String(fakeLocation), "712345678901", descriptor.base64EncodedString(), "9999:9999"] {
            XCTAssertFalse(json.contains(secret))
        }
    }

    func testStandardCaptureAndSilentReproductionUseOnlyTheSelectedEndpoint() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        channel.featureReadResponse = { _, _ in Data([0x0b, 73]) }
        let input = source([endpoint { channel }, endpoint(vendor: 0x9999), endpoint(transport: "Bluetooth")])
        let first = try ReceiverSupport.preview(vidPid: model, slot: 0, appVersion: "0.9.0", source: input, clock: clock.receiverClock)
        let report = try object(first)
        XCTAssertEqual(report["appVersion"] as? String, "0.9.0")
        let reading = try XCTUnwrap(report["reading"] as? [String: Any])
        XCTAssertEqual(reading["percent"] as? Int, 73)
        XCTAssertEqual(reading["peripheralLink"] as? String, "online")
        XCTAssertEqual(reading["availability"] as? String, "current")
        XCTAssertEqual(reading["outcome"] as? String, "completed")
        XCTAssertNil(reading["issue"])

        // A follow-up offline regression can recreate the result by changing this synthetic
        // response, not by sending a contributor's bytes to any physical device.
        channel.featureReadResponse = { _, _ in nil }
        let second = try ReceiverSupport.preview(vidPid: model, slot: 0, appVersion: "0.9.0", source: input, clock: clock.receiverClock)
        let silent = try XCTUnwrap(object(second)["reading"] as? [String: Any])
        XCTAssertEqual(silent["issue"] as? String, "noResponse")
        XCTAssertEqual(silent["availability"] as? String, "unavailable")
        XCTAssertNil(silent["percent"], "An isolated capture must not reuse a previous reading")
        XCTAssertEqual(channel.operations, [.getFeature(0x0b, 2), .getFeature(0x0b, 2)])
    }

    func testOnlySpecifiedLogitechSlotAndNoNameOrTypeQueries() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let receiver = endpoint(vendor: 0x046d, product: 0xc53f, descriptor: logitechDescriptor) { channel }
        channel.outputResponse = { reportID, payload, _ in
            let bytes = [UInt8](payload)
            guard reportID == 0x10, bytes.count == 6, bytes[0] == 3 else {
                XCTFail("Unexpected report or Logitech slot")
                return nil
            }
            let featureIndex = bytes[1], function = bytes[2]
            if featureIndex == 0 {
                XCTAssertEqual(Array(bytes[3...4]), [0x10, 0x04], "No name or device-type feature lookups")
                return (0x10, Data([0x10, 3, 0, function, 6, 0, 0]))
            }
            XCTAssertEqual(featureIndex, 6)
            XCTAssertEqual(function, Logitech.subID(1))
            return (0x10, Data([0x10, 3, 6, function, 81, 0, 0]))
        }
        let preview = try ReceiverSupport.preview(vidPid: "046D:C53F", slot: 3, appVersion: "0.9.0", source: source([receiver]), clock: clock.receiverClock)
        let report = try object(preview)
        XCTAssertEqual(report["vidPid"] as? String, "046d:c53f")
        let reading = try XCTUnwrap(report["reading"] as? [String: Any])
        XCTAssertEqual(reading["slot"] as? Int, 3)
        XCTAssertEqual(reading["percent"] as? Int, 81)
        // Each HID++ request sends a short drain before the verified exchange.
        XCTAssertEqual(channel.operations.count, 4)
    }

    func testProbeThatYieldsReportsTheBudgetLimitNotANonResponse() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        // A first HID++ exchange can get stuck in the driver. No slot may be declared
        // empty if the remainder of this one-pass capture never had a chance to run.
        channel.outputResponse = { _, _, _ in clock.advance(2.5); return nil }
        let receiver = endpoint(vendor: 0x046d, product: 0xc53f, descriptor: logitechDescriptor) { channel }
        let preview = try ReceiverSupport.preview(vidPid: "046d:c53f", slot: 3, appVersion: "0.9.0",
                                                 source: source([receiver]), clock: clock.receiverClock)
        let result = try XCTUnwrap(object(preview)["reading"] as? [String: Any])
        XCTAssertEqual(result["outcome"] as? String, "budgetLimited")
        XCTAssertEqual(result["peripheralLink"] as? String, "unconfirmed")
        XCTAssertNil(result["issue"])
        XCTAssertNil(result["percent"])
        XCTAssertEqual(channel.operations.count, 1)
    }

    func testUnknownAndDeniedAreTypedWithoutDeviceStrings() throws {
        let unknown = try ReceiverSupport.preview(vidPid: model, slot: 0, appVersion: "0.9.0",
                                                  source: source([endpoint(descriptor: Data())]))
        let unsupported = try XCTUnwrap(object(unknown)["reading"] as? [String: Any])
        XCTAssertEqual(unsupported["outcome"] as? String, "notSupported")
        XCTAssertEqual(unsupported["issue"] as? String, "unsupportedProtocol")

        let channel = ReplayReceiverChannel()
        channel.openError = kIOReturnNotPermitted
        let denied = try ReceiverSupport.preview(vidPid: model, slot: 0, appVersion: "0.9.0",
                                                 source: source([endpoint { channel }], access: kIOHIDAccessTypeDenied))
        let report = try object(denied)
        XCTAssertEqual(report["inputMonitoring"] as? String, "denied")
        XCTAssertEqual((report["reading"] as? [String: Any])?["issue"] as? String, "inputMonitoringDenied")
        XCTAssertTrue(channel.operations.isEmpty)
    }

    func testAmbiguousOrInvalidSelectionDoesNotContactHardware() throws {
        let inputs: [(String, UInt8?, [ReceiverEndpoint], ReceiverSupport.SelectionError)] = [
            (model, 0, [endpoint(), endpoint(location: 20)], .ambiguous),
            (model, nil, [endpoint(location: 0)], .unknownLocation),
            ("not-a-model", nil, [], .invalidVIDPID),
            (model, nil, [], .notFound),
            (model, 1, [endpoint()], .invalidSlot),
            ("046d:c53f", 0, [endpoint(vendor: 0x046d, product: 0xc53f, descriptor: logitechDescriptor)], .invalidSlot),
        ]
        for (selector, slot, endpoints, expected) in inputs {
            XCTAssertThrowsError(try ReceiverSupport.preview(vidPid: selector, slot: slot, appVersion: "0.9.0", source: source(endpoints))) {
                XCTAssertEqual($0 as? ReceiverSupport.SelectionError, expected)
            }
        }
        let candidates = ReceiverSupport.list(source: source([endpoint(), endpoint(interface: 2), endpoint(location: 20),
                                                               endpoint(transport: "Bluetooth")]))
        XCTAssertEqual(candidates.map(\.vidPid), [model])
        XCTAssertEqual(candidates.map(\.count), [2])
    }

    func testNameOnlyLogitechMatchDoesNotIssueHIDPPQueries() throws {
        let legacy = endpoint(vendor: 0x046d, product: 0xbeef, descriptor: Data(), name: "Fixture Receiver")
        XCTAssertEqual(ReceiverTable.kind(for: legacy.info), .logitech, "Normal polling still permits its legacy name match")
        let preview = try ReceiverSupport.preview(vidPid: "046d:beef", slot: 1, appVersion: "0.9.0", source: source([legacy]))
        let reading = try XCTUnwrap(object(preview)["reading"] as? [String: Any])
        XCTAssertEqual(reading["outcome"] as? String, "notSupported")
    }

    func testLogitechRejectsMalformedOrOneWayReportLayouts() throws {
        // The normal profile matcher accepts these short OUT lengths. A support capture
        // must not send to a malformed ID item or to an interface with no matching input.
        let malformed = Data([0x86, 0x10, 0, 0x75, 8, 0x95, 6, 0x91, 2, 0x81, 2])
        let oneWay = Data([0x85, 0x10, 0x75, 8, 0x95, 6, 0x91, 2])
        for descriptor in [malformed, oneWay] {
            let receiver = endpoint(vendor: 0x046d, product: 0xc53f, descriptor: descriptor)
            XCTAssertEqual(ReceiverTable.kind(for: receiver.info), .logitech)
            let preview = try ReceiverSupport.preview(vidPid: "046d:c53f", slot: 1, appVersion: "0.9.0", source: source([receiver]))
            XCTAssertEqual((try object(preview)["reading"] as? [String: Any])?["outcome"] as? String, "notSupported")
        }
    }

    func testEqualPriorityInterfacesCanBeListedButNeverPickedForAProbe() throws {
        let endpoints = [endpoint(interface: 1), endpoint(interface: 2)]
        let preview = try ReceiverSupport.preview(vidPid: model, slot: nil, appVersion: "0.9.0", source: source(endpoints))
        let report = try object(preview)
        XCTAssertEqual((report["interfaces"] as? [[String: Any]])?.count, 2)
        XCTAssertNil(report["matchedProtocol"], "No unique primary profile")
        for interfaces in [endpoints, endpoints.reversed().map { $0 }] {
            XCTAssertThrowsError(try ReceiverSupport.preview(vidPid: model, slot: 0, appVersion: "0.9.0", source: source(interfaces))) {
                XCTAssertEqual($0 as? ReceiverSupport.SelectionError, .ambiguousInterfaces)
            }
        }
    }

    func testOmniDoesNotPickAnArbitrarySecondaryInterface() throws {
        let primary = endpoint(vendor: 0x0b05, product: 0x1ace, descriptor: Data([0x85, 1, 0x75, 8, 0x95, 63, 0x91, 2, 0x81, 2]),
                               interface: 2, usagePage: 0xff02)
        let secondary = endpoint(vendor: 0x0b05, product: 0x1ace, descriptor: Data([0x85, 2, 0x75, 8, 0x95, 63, 0x91, 2]),
                                 interface: 2, usage: 2)
        XCTAssertEqual(ReceiverTable.kind(for: primary.info), .asusOmni)
        XCTAssertTrue(ReceiverTable.isASUSOmniBatteryInterface(secondary.info))
        XCTAssertThrowsError(try ReceiverSupport.preview(vidPid: "0b05:1ace", slot: 0, appVersion: "0.9.0",
                                                         source: source([primary, secondary, secondary]))) {
            XCTAssertEqual($0 as? ReceiverSupport.SelectionError, .ambiguousInterfaces)
        }
        let missing = try ReceiverSupport.preview(vidPid: "0b05:1ace", slot: 0, appVersion: "0.9.0", source: source([primary]))
        XCTAssertEqual((try object(missing)["reading"] as? [String: Any])?["outcome"] as? String, "notSupported")
    }

    func testExportWritesPreviewBytesAndNeverClobbersExistingFiles() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let files = FileManager.default
        try files.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? files.removeItem(at: folder) }
        let destination = folder.appendingPathComponent("receiver-report.json")
        let preview = try ReceiverSupport.preview(vidPid: model, slot: nil, appVersion: "0.9.0", source: source([endpoint()]))
        XCTAssertFalse(files.fileExists(atPath: destination.path))
        try preview.writeNewFile(to: destination)
        XCTAssertEqual(try Data(contentsOf: destination), preview.json)

        let original = Data("keep existing".utf8)
        try original.write(to: destination)
        XCTAssertThrowsError(try preview.writeNewFile(to: destination))
        let link = folder.appendingPathComponent("symlink.json")
        try files.createSymbolicLink(at: link, withDestinationURL: destination)
        XCTAssertThrowsError(try preview.writeNewFile(to: link))
        XCTAssertEqual(try Data(contentsOf: destination), original)
    }
}
