import Foundation
import IOKit.hid
import XCTest
@testable import BatteryHarborCore

final class MemoryPreferenceValues: PreferenceValues {
    private var values: [String: Any] = [:]

    func object(forKey key: String) -> Any? { values[key] }
    func set(_ value: Any?, forKey key: String) { values[key] = value }
}

final class ReplayPowerSources: ReceiverPowerSourceSink {
    private(set) var readings: [String: BatteryReading] = [:]
    private(set) var withdrawals: [String] = []

    func publish(identity: String, name: String, category: String, reading: BatteryReading) -> Bool {
        readings[identity] = reading
        return true
    }

    func withdraw(identity: String) {
        readings.removeValue(forKey: identity)
        withdrawals.append(identity)
    }
}

final class ReplayReceiverClock {
    var uptime: TimeInterval = 1
    var date = Date(timeIntervalSince1970: 1_700_000_000)
    var receiverClock: ReceiverClock { ReceiverClock(date: { self.date }, uptime: { self.uptime }) }

    func advance(_ seconds: TimeInterval) {
        uptime += seconds
        date.addTimeInterval(seconds)
    }
}

final class ReplayReceiverChannel: ReceiverChannel {
    enum Operation: Equatable {
        case output(UInt8, Data, TimeInterval)
        case featureQuery(UInt8, Data)
        case getFeature(UInt8, Int)
    }

    var allowedInputReports: Set<UInt32> = []
    private(set) var lastError: IOReturn = kIOReturnSuccess
    private(set) var rejected = false
    var isCancelled: (() -> Bool)?
    var openError: IOReturn = kIOReturnSuccess
    var outputResponse: ((UInt8, Data, TimeInterval) -> ReceiverFrame?)?
    var featureQueryResponse: ((UInt8, Data) -> Data?)?
    var featureReadResponse: ((UInt8, Int) -> Data?)?
    private(set) var operations: [Operation] = []
    private(set) var openCount = 0
    private var inputHandler: ((UInt32, Data) -> Void)?

    func open() -> Bool {
        openCount += 1
        lastError = openError
        return openError == kIOReturnSuccess
    }

    func close() {}

    func setInputHandler(_ handler: ((UInt32, Data) -> Void)?) { inputHandler = handler }

    func push(reportID: UInt32, data: Data) {
        guard allowedInputReports.isEmpty || allowedInputReports.contains(reportID) else { return }
        inputHandler?(reportID, data)
    }

    func exchange(reportID: UInt8, payload: Data, timeout: TimeInterval,
                  match: (UInt32, Data) -> Bool, reject: ((UInt32, Data) -> Bool)?) -> ReceiverFrame? {
        operations.append(.output(reportID, payload, timeout))
        rejected = false
        guard let outputResponse else {
            XCTFail("Unexpected Output report \(reportID)")
            return nil
        }
        lastError = kIOReturnTimeout
        if let frame = outputResponse(reportID, payload, timeout),
           allowedInputReports.isEmpty || allowedInputReports.contains(frame.reportID) {
            push(reportID: frame.reportID, data: frame.data)
            if match(frame.reportID, frame.data) {
                lastError = kIOReturnSuccess
                return frame
            }
            if reject?(frame.reportID, frame.data) == true {
                rejected = true
                lastError = kIOReturnNotFound
            }
        }
        return nil
    }

    func featureQuery(_ query: Data, reportID: UInt8, delay: TimeInterval) -> Data? {
        operations.append(.featureQuery(reportID, query))
        guard let featureQueryResponse else {
            XCTFail("Unexpected Feature Set \(reportID)")
            return nil
        }
        let response = featureQueryResponse(reportID, query)
        lastError = response == nil ? kIOReturnTimeout : kIOReturnSuccess
        return response
    }

    func readFeatureReport(reportID: UInt8, byteCount: Int) -> Data? {
        operations.append(.getFeature(reportID, byteCount))
        guard let featureReadResponse else {
            XCTFail("Unexpected Feature Get \(reportID)")
            return nil
        }
        let response = featureReadResponse(reportID, byteCount)
        lastError = response == nil ? kIOReturnTimeout : kIOReturnSuccess
        return response
    }
}

func makeReplayEngine(source: ReceiverSource = ReceiverSource(enumerate: { [] }, inputAccess: { kIOHIDAccessTypeGranted }),
                      defaults: MemoryPreferenceValues = MemoryPreferenceValues(),
                      publisher: ReplayPowerSources = ReplayPowerSources(),
                      clock: ReceiverClock = .system) -> BatteryEngine {
    BatteryEngine(source: source, preferences: ReceiverPreferences(defaults: defaults), publisher: publisher, clock: clock)
}
