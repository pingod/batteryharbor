import Foundation
import IOKit.hid

/// The engine owns channels on its existing run-loop thread. Discovery and channel creation
/// are separate so a replay can supply interfaces without instantiating an IOHIDDevice.
struct ReceiverEndpoint {
    let info: HIDDeviceInfo
    /// Transient I/O Registry interface identity. Never persisted as a device preference.
    var generation: UInt64? = nil
    let makeChannel: () -> any ReceiverChannel
}

struct ReceiverSource {
    let enumerate: () -> [ReceiverEndpoint]
    let inputAccess: () -> IOHIDAccessType

    static var system: Self { system(rawLogging: true) }

    static func system(rawLogging: Bool) -> Self {
        Self(enumerate: {
            HIDEnumerator.all().map { device in
                var entryID: UInt64 = 0
                let service = IOHIDDeviceGetService(device.handle)
                let generation = service != 0 && IORegistryEntryGetRegistryEntryID(service, &entryID) == kIOReturnSuccess
                    ? entryID : nil
                return ReceiverEndpoint(info: device.info, generation: generation) {
                    HIDChannel(device: device.handle, rawLogging: rawLogging)
                }
            }
        }, inputAccess: {
            IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)
        })
    }
}

struct ReceiverClock {
    let date: () -> Date
    let uptime: () -> TimeInterval

    private static let reference = ContinuousClock().now

    /// Unlike the host's awake uptime, this keeps advancing across system sleep.
    static func monotonicTime() -> TimeInterval {
        let elapsed = reference.duration(to: ContinuousClock().now).components
        return Double(elapsed.seconds) + Double(elapsed.attoseconds) * 1e-18
    }

    static var system: Self { Self(date: { Date() }, uptime: monotonicTime) }
}

typealias ReceiverFrame = (reportID: UInt32, data: Data)

protocol ReceiverChannel: AnyObject {
    var allowedInputReports: Set<UInt32> { get set }
    var lastError: IOReturn { get }
    var rejected: Bool { get }
    var isCancelled: (() -> Bool)? { get set }
    func open() -> Bool
    func close()
    func setInputHandler(_ handler: ((UInt32, Data) -> Void)?)
    func exchange(reportID: UInt8, payload: Data, timeout: TimeInterval,
                  match: (UInt32, Data) -> Bool, reject: ((UInt32, Data) -> Bool)?) -> ReceiverFrame?
    func featureQuery(_ query: Data, reportID: UInt8, delay: TimeInterval) -> Data?
    func readFeatureReport(reportID: UInt8, byteCount: Int) -> Data?
}

extension ReceiverChannel {
    func exchange(reportID: UInt8, payload: Data, timeout: TimeInterval = 0.65,
                  match: (UInt32, Data) -> Bool) -> ReceiverFrame? {
        exchange(reportID: reportID, payload: payload, timeout: timeout, match: match, reject: nil)
    }

    func featureQuery(_ query: Data, delay: TimeInterval) -> Data? {
        featureQuery(query, reportID: 0, delay: delay)
    }

    /// Some receivers only flush the previous answer on the next OUT report. A short drain
    /// and then a verified exchange share this policy in the engine, CLI, and replays.
    func verifiedExchange(reportID: UInt8, payload: Data, timeout: TimeInterval,
                          match: (UInt32, Data) -> Bool, reject: ((UInt32, Data) -> Bool)?) -> ReceiverFrame? {
        _ = exchange(reportID: reportID, payload: payload, timeout: min(0.08, timeout), match: match, reject: reject)
        if rejected { return nil }
        if let reply = exchange(reportID: reportID, payload: payload, timeout: timeout, match: match, reject: reject) {
            return reply
        }
        if rejected { return nil }
        return exchange(reportID: reportID, payload: payload, timeout: timeout, match: match, reject: reject)
    }
}

extension HIDChannel: ReceiverChannel {}

protocol ReceiverPowerSourceSink {
    func publish(identity: String, name: String, category: String, reading: BatteryReading) -> Bool
    func withdraw(identity: String)
}

extension PowerSourcePublisher: ReceiverPowerSourceSink {}
