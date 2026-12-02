import Foundation
import IOKit
import IOKit.hid

/// A discovered HID interface plus its live IOHIDDevice handle.
public struct HIDDevice {
    public let info: HIDDeviceInfo
    public let handle: IOHIDDevice
}

public enum HIDEnumerator {
    /// Every HID device the system currently exposes, with the parent interface number.
    public static func all() -> [HIDDevice] {
        let manager = IOHIDManagerCreate(kCFAllocatorDefault, 0)
        IOHIDManagerSetDeviceMatching(manager, nil)
        var result: [HIDDevice] = []
        if let devices = IOHIDManagerCopyDevices(manager) as? Set<IOHIDDevice> {
            for device in devices {
                guard let info = describe(device) else { continue }
                result.append(HIDDevice(info: info, handle: device))
            }
        }
        return result
    }

    /// Reads the properties the receiver tables match on.
    public static func describe(_ device: IOHIDDevice) -> HIDDeviceInfo? {
        func value(_ key: String) -> AnyObject? {
            IOHIDDeviceGetProperty(device, key as CFString)
        }
        guard let vendor = value(kIOHIDVendorIDKey) as? NSNumber,
              let product = value(kIOHIDProductIDKey) as? NSNumber else { return nil }
        let interface = IORegistryEntrySearchCFProperty(IOHIDDeviceGetService(device), "IOService",
                                                        "bInterfaceNumber" as CFString, kCFAllocatorDefault,
                                                        IOOptionBits(kIORegistryIterateRecursively | kIORegistryIterateParents))
        return HIDDeviceInfo(
            vendorID: vendor.uint16Value,
            productID: product.uint16Value,
            product: value(kIOHIDProductKey) as? String,
            transport: value(kIOHIDTransportKey) as? String ?? "",
            usagePage: (value(kIOHIDPrimaryUsagePageKey) as? NSNumber)?.uint16Value ?? 0,
            usage: (value(kIOHIDPrimaryUsageKey) as? NSNumber)?.uint16Value ?? 0,
            locationID: (value(kIOHIDLocationIDKey) as? NSNumber)?.uint32Value ?? 0,
            interfaceNumber: (interface as? NSNumber)?.intValue,
            reportDescriptor: value(kIOHIDReportDescriptorKey) as? Data ?? Data(),
            batteryElements: batteryElements(of: device)
        )
    }

    /// Asks IOKit for the Feature elements that could be a standard battery level.
    ///
    /// The filter is the element *type* only, and the usage pages are matched in Swift. An
    /// interface can expose thousands of elements (8977 on one receiver here) and this runs
    /// every ten seconds, so asking for features alone keeps it to a handful; asking with an
    /// array of usage pages would rely on the matching dictionary accepting arrays, which is
    /// not worth the doubt when the page check is one comparison.
    ///
    /// The device does not need to be open, so this stays inside the rule that the app never
    /// opens an interface it cannot identify.
    static func batteryElements(of device: IOHIDDevice) -> [HIDElementInfo] {
        let matching: [String: Any] = [kIOHIDElementTypeKey: kIOHIDElementTypeFeature]
        guard let elements = IOHIDDeviceCopyMatchingElements(device, matching as CFDictionary, 0)
                as? [IOHIDElement] else { return [] }
        let pages = Set(StandardBattery.usages.map(\.page))
        return elements.filter { pages.contains(UInt16(truncatingIfNeeded: IOHIDElementGetUsagePage($0))) }
            .map { element in
            let size = Int(IOHIDElementGetReportSize(element))
            let count = Int(IOHIDElementGetReportCount(element))
            let minimum = IOHIDElementGetLogicalMin(element)
            let maximum = IOHIDElementGetLogicalMax(element)
            return HIDElementInfo(usagePage: UInt16(truncatingIfNeeded: IOHIDElementGetUsagePage(element)),
                                  usage: UInt16(truncatingIfNeeded: IOHIDElementGetUsage(element)),
                                  reportID: UInt8(truncatingIfNeeded: IOHIDElementGetReportID(element)),
                                  reportSize: size, reportCount: count,
                                  logicalMinimum: Int(truncatingIfNeeded: minimum),
                                  logicalMaximum: Int(truncatingIfNeeded: maximum),
                                  isFeature: true)
        }
    }
}

/// Request/response channel over one HID interface. Replies are matched by the caller, so a
/// stale answer cannot be mistaken for the current one when the caller verifies (see
/// `exchangeVerified`).
public final class HIDChannel {
    private let device: IOHIDDevice
    private var frames: [(reportID: UInt32, data: Data)] = []
    /// `opened` and `scheduledRunLoop` are guarded: `close()` also runs from `deinit`, which
    /// can happen on any thread, while the device must be unscheduled from the loop that
    /// scheduled it. `frames` stays confined to the scheduling loop (the engine thread).
    private let stateLock = NSLock()
    private var opened = false
    private var scheduledRunLoop: CFRunLoop?

    private var isOpen: Bool { stateLock.withLock { opened } }
    private let buffer = UnsafeMutablePointer<UInt8>.allocate(capacity: 1024)
    private var inputHandler: ((UInt32, Data) -> Void)?

    public var allowedInputReports: Set<UInt32> = []
    public private(set) var lastError: IOReturn = 0
    /// True when the last exchange ended because the device answered "no such thing" instead of
    /// staying silent. A receiver that says "no device on this slot" in 10 ms should not make the
    /// caller sit out three timeouts before believing it.
    public private(set) var rejected = false
    /// Polled while waiting for a reply, so a shutdown does not have to wait out a timeout.
    public var isCancelled: (() -> Bool)?

    // The support export must stay redacted even when a shell has BB_DEBUG set.
    private let rawLogging: Bool

    public convenience init(device: IOHIDDevice) {
        self.init(device: device, rawLogging: true)
    }

    init(device: IOHIDDevice, rawLogging: Bool) {
        self.device = device
        self.rawLogging = rawLogging
        IOHIDDeviceRegisterInputReportCallback(device, buffer, 1024, { context, result, _, _, reportID, pointer, length in
            guard let context else { return }
            let channel = Unmanaged<HIDChannel>.fromOpaque(context).takeUnretainedValue()
            channel.receive(result: result, reportID: reportID, pointer: pointer, length: length)
        }, Unmanaged.passUnretained(self).toOpaque())
    }

    deinit {
        // Close before freeing: `buffer` is the storage the device's input-report callback
        // writes into, and the device stays scheduled on a run loop until it is closed.
        close()
        buffer.deallocate()
    }

    private func receive(result: IOReturn, reportID: UInt32, pointer: UnsafeMutablePointer<UInt8>, length: Int) {
        guard result == kIOReturnSuccess, length > 0, length <= 1024 else { return }
        if !allowedInputReports.isEmpty && !allowedInputReports.contains(reportID) { return }
        let data = Data(bytes: pointer, count: length)
        if rawLogging, ProcessInfo.processInfo.environment["BB_DEBUG"] != nil {
            FileHandle.standardError.write("frame id=\(String(format: "%02x", reportID)) len=\(length) \(data.map { String(format: "%02x", $0) }.joined(separator: " "))\n".data(using: .utf8)!)
        }
        inputHandler?(reportID, data)
        if frames.count < 64 { frames.append((reportID, data)) }
    }

    public func setInputHandler(_ handler: ((UInt32, Data) -> Void)?) { inputHandler = handler }

    public func open() -> Bool {
        guard !isOpen else { return true }
        lastError = IOHIDDeviceOpen(device, IOOptionBits(kIOHIDOptionsTypeNone))
        guard lastError == kIOReturnSuccess else { return false }
        // Capture the loop that schedules the device: IOHIDDevice requires the same
        // CFRunLoopRef to unschedule, and `close()` may run on another thread (deinit).
        let loop: CFRunLoop = CFRunLoopGetCurrent()
        stateLock.withLock {
            scheduledRunLoop = loop
            opened = true
        }
        IOHIDDeviceScheduleWithRunLoop(device, loop, CFRunLoopMode.defaultMode.rawValue)
        return true
    }

    public func close() {
        let loop: CFRunLoop? = stateLock.withLock { () -> CFRunLoop? in
            guard opened else { return nil }
            opened = false
            let loop = scheduledRunLoop
            scheduledRunLoop = nil
            return loop
        }
        guard let loop else { return }
        IOHIDDeviceUnscheduleFromRunLoop(device, loop, CFRunLoopMode.defaultMode.rawValue)
        // Wake the engine thread so it stops waiting for reports that can no longer arrive.
        CFRunLoopWakeUp(loop)
        IOHIDDeviceClose(device, IOOptionBits(kIOHIDOptionsTypeNone))
    }

    /// Writes `payload` as an output report and waits for a matching input report.
    /// The report ID is the first byte of the buffer, which these receivers require.
    /// `reject` recognises a definitive negative answer (a vendor error frame): it ends the wait
    /// immediately and sets `rejected`, so a "no device here" reply costs one round trip instead
    /// of the full timeout.
    public func exchange(reportID: UInt8, payload: Data, timeout: TimeInterval = 0.65,
                         match: (UInt32, Data) -> Bool,
                         reject: ((UInt32, Data) -> Bool)? = nil) -> (reportID: UInt32, data: Data)? {
        rejected = false
        guard isOpen, timeout > 0, isCancelled?() != true else { lastError = kIOReturnAborted; return nil }
        let deadline = ReceiverClock.monotonicTime() + timeout
        frames.removeAll()
        var packet = Data()
        if reportID != 0 { packet.append(reportID) }
        packet.append(payload)
        guard !packet.isEmpty else { lastError = kIOReturnBadArgument; return nil }
        lastError = packet.withUnsafeBytes { raw in
            IOHIDDeviceSetReport(device, kIOHIDReportTypeOutput, CFIndex(reportID), raw.bindMemory(to: UInt8.self).baseAddress!, CFIndex(packet.count))
        }
        guard lastError == kIOReturnSuccess else { return nil }
        while true {
            let remaining = deadline - ReceiverClock.monotonicTime()
            guard remaining > 0 else { break }
            CFRunLoopRunInMode(.defaultMode, min(0.02, remaining), true)
            if isCancelled?() == true { frames.removeAll(); lastError = kIOReturnAborted; return nil }
            if let hit = frames.first(where: { match($0.reportID, $0.data) }) { return (hit.reportID, hit.data) }
            if let reject, frames.contains(where: { reject($0.reportID, $0.data) }) {
                frames.removeAll()
                rejected = true
                lastError = kIOReturnNotFound
                return nil
            }
            frames.removeAll()
        }
        lastError = kIOReturnTimeout
        return nil
    }

    /// Some receivers release a reply only after the next OUT report, so the first answer can
    /// belong to the previous request. Drain with a short identical send, then keep the answer
    /// to a second, identical read-only query. A rejection is final and never retried.
    public func exchangeVerified(reportID: UInt8, payload: Data, timeout: TimeInterval = 0.3,
                                 match: (UInt32, Data) -> Bool,
                                 reject: ((UInt32, Data) -> Bool)? = nil) -> (reportID: UInt32, data: Data)? {
        verifiedExchange(reportID: reportID, payload: payload, timeout: timeout, match: match, reject: reject)
    }

    public func featureQuery(_ query: Data, reportID: UInt8 = 0, delay: TimeInterval = 0.05) -> Data? {
        guard isOpen, isCancelled?() != true, !query.isEmpty, query.count + 1 <= 1024 else { return nil }
        var packet = Data()
        if reportID != 0 { packet.append(reportID) }
        packet.append(query)
        lastError = packet.withUnsafeBytes { raw in
            IOHIDDeviceSetReport(device, kIOHIDReportTypeFeature, CFIndex(reportID), raw.bindMemory(to: UInt8.self).baseAddress!, CFIndex(packet.count))
        }
        guard lastError == kIOReturnSuccess else { return nil }
        let settledAt = ReceiverClock.monotonicTime() + delay
        while true {
            guard isCancelled?() != true else { lastError = kIOReturnAborted; return nil }
            let remaining = settledAt - ReceiverClock.monotonicTime()
            guard remaining > 0 else { break }
            CFRunLoopRunInMode(.defaultMode, min(0.02, remaining), false)
        }
        return getFeatureReport(reportID: reportID, byteCount: packet.count, seedReportID: true)
    }

    /// Read a Feature report directly, without sending any SetReport to the device.
    func readFeatureReport(reportID: UInt8, byteCount: Int) -> Data? {
        getFeatureReport(reportID: reportID, byteCount: byteCount, seedReportID: false)
    }

    private func getFeatureReport(reportID: UInt8, byteCount: Int, seedReportID: Bool) -> Data? {
        guard isOpen, isCancelled?() != true else { lastError = kIOReturnAborted; return nil }
        guard (1...1024).contains(byteCount) else { lastError = kIOReturnBadArgument; return nil }
        var reply = [UInt8](repeating: 0, count: byteCount)
        if seedReportID { reply[0] = reportID }
        var length = reply.count
        lastError = IOHIDDeviceGetReport(device, kIOHIDReportTypeFeature, CFIndex(reportID), &reply, &length)
        guard lastError == kIOReturnSuccess, length > 0, length <= reply.count else { return nil }
        return Data(reply.prefix(length))
    }
}