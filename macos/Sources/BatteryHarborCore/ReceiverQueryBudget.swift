import Foundation
import IOKit.hid

/// Receiver attempts share an absolute per-pass limit, but track their own defer outcome.
/// Synchronous IOKit calls can overrun the limit; do not start more work after they return.
final class ReceiverQueryBudget {
    private let deadline: TimeInterval
    private let uptime: () -> TimeInterval
    private(set) var deferred = false
    private(set) var startedQuery = false
    private(set) var overranOperationWindow = false

    init(deadline: TimeInterval, uptime: @escaping () -> TimeInterval) {
        self.deadline = deadline
        self.uptime = uptime
    }

    var remaining: TimeInterval { max(0, deadline - uptime()) }

    func allow(minimum: TimeInterval = 0) -> Bool {
        let available = remaining
        if available > 0, available >= minimum { return true }
        deferred = true
        return false
    }

    func deferWork() { deferred = true }
    func measure<T>(window: TimeInterval, _ operation: () -> T) -> T {
        let start = uptime()
        defer {
            // Timers can overshoot their requested wake slightly under ordinary load.
            if uptime() - start > window + 0.02 { overranOperationWindow = true }
        }
        return operation()
    }

    func startQuery() { startedQuery = true }
}

/// Adds the same budget at the boundary used by both live HID and the replay transport.
/// A listener keeps its raw channel open; the bounded view only lives during an attempt.
final class BudgetedReceiverChannel: ReceiverChannel {
    private let base: any ReceiverChannel
    private let budget: ReceiverQueryBudget
    private var skipped = false
    private(set) var rejected = false

    init(_ base: any ReceiverChannel, budget: ReceiverQueryBudget) {
        self.base = base
        self.budget = budget
    }

    var allowedInputReports: Set<UInt32> {
        get { base.allowedInputReports }
        set { base.allowedInputReports = newValue }
    }
    var isCancelled: (() -> Bool)? {
        get { base.isCancelled }
        set { base.isCancelled = newValue }
    }
    var lastError: IOReturn { skipped ? kIOReturnTimeout : base.lastError }

    func open() -> Bool {
        guard begin() else { return false }
        return budget.measure(window: budget.remaining) { base.open() }
    }
    func close() { base.close() }
    func setInputHandler(_ handler: ((UInt32, Data) -> Void)?) { base.setInputHandler(handler) }

    func exchange(reportID: UInt8, payload: Data, timeout: TimeInterval,
                  match: (UInt32, Data) -> Bool, reject: ((UInt32, Data) -> Bool)?) -> ReceiverFrame? {
        rejected = false
        guard begin() else { return nil }
        let allowed = min(timeout, budget.remaining)
        guard allowed > 0 else {
            budget.deferWork()
            return nil
        }
        let reply = untilDeadline(window: allowed) {
            base.exchange(reportID: reportID, payload: payload, timeout: allowed, match: match, reject: reject)
        }
        rejected = base.rejected
        let clippedWait = allowed < timeout && base.lastError == kIOReturnTimeout
        let hitDeadline = budget.remaining == 0 && base.lastError == kIOReturnAborted
        if reply == nil, !rejected, clippedWait || hitDeadline { budget.deferWork() }
        return reply
    }

    func featureQuery(_ query: Data, reportID: UInt8, delay: TimeInterval) -> Data? {
        // Shortening the required settling delay would change the query, not just its budget.
        guard begin(minimum: delay) else { return nil }
        let reply = untilDeadline { base.featureQuery(query, reportID: reportID, delay: delay) }
        if reply == nil, base.lastError == kIOReturnAborted, budget.remaining == 0 { budget.deferWork() }
        return reply
    }

    func readFeatureReport(reportID: UInt8, byteCount: Int) -> Data? {
        guard begin() else { return nil }
        let reply = untilDeadline { base.readFeatureReport(reportID: reportID, byteCount: byteCount) }
        if reply == nil, base.lastError == kIOReturnAborted, budget.remaining == 0 { budget.deferWork() }
        return reply
    }

    /// Close an already-started protocol session even during shutdown. Only the closing
    /// command bypasses cancellation, with minimal waiting when stopped or out of budget.
    func finishSession(reportID: UInt8, payload: Data, maxReplyWait: TimeInterval) {
        let cancellation = base.isCancelled
        let wait = cancellation?() == true ? 0.001 : max(0.001, min(maxReplyWait, budget.remaining))
        base.isCancelled = nil
        defer { base.isCancelled = cancellation }
        _ = base.exchange(reportID: reportID, payload: payload, timeout: wait) { _, _ in true }
    }

    private func begin(minimum: TimeInterval = 0) -> Bool {
        skipped = !budget.allow(minimum: minimum)
        return !skipped
    }

    private func untilDeadline<T>(window: TimeInterval? = nil, _ operation: () -> T) -> T {
        budget.startQuery()
        let previous = base.isCancelled
        base.isCancelled = { [budget] in previous?() == true || budget.remaining == 0 }
        defer { base.isCancelled = previous }
        return budget.measure(window: window ?? budget.remaining, operation)
    }
}
