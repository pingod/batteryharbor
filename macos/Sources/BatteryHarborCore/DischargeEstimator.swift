import Foundation

/// A bounded, per-battery model. Only Summary crosses launches. A connection's
/// ends must be observed in the same process before elapsed time can count.
public struct DischargeEstimator {
    public struct Policy: Sendable {
        public static let version = 1
        public static let current = Policy()
        public let window: Int
        public let minimumDrop: Int
        public let minimumDuration: TimeInterval
        public let rateTolerance: Double

        public init(window: Int = 3, minimumDrop: Int = 5, minimumDuration: TimeInterval = 900,
                    rateTolerance: Double = 1.5) {
            precondition(window > 0 && minimumDrop > 0 && minimumDuration > 0 && rateTolerance >= 1)
            self.window = window
            self.minimumDrop = minimumDrop
            self.minimumDuration = minimumDuration
            self.rateTolerance = rateTolerance
        }
    }

    struct Interval: Codable, Equatable {
        var drop = 0
        var seconds: TimeInterval = 0
        var falls = 0
        var rate: Double { Double(drop) / seconds }
    }

    public struct Summary: Codable, Equatable {
        var recent: [Interval] = []
        var pending = Interval()
        public init() {}
        public var hasObservations: Bool { !recent.isEmpty || pending.seconds > 0 }
    }

    public enum Forecast: Equatable {
        case learning, variable, unavailable
        case hours(Double)
    }

    public private(set) var summary: Summary
    public private(set) var forecast: Forecast = .learning
    public private(set) var completedInterval = false
    private let policy: Policy
    private var last: (stamp: Date, percent: Int)?
    private var floor = 0
    private var falling = false

    public init(summary: Summary = Summary(), policy: Policy = .current) {
        self.summary = summary
        self.policy = policy
        if summary.recent.count > policy.window { self.summary.recent = Array(summary.recent.suffix(policy.window)) }
    }

    public mutating func interrupt() {
        last = nil
        falling = false
        forecast = .learning
        completedInterval = false
    }

    @discardableResult
    public mutating func observe(percent: Int, at stamp: Date, charging: Bool?, full: Bool?,
                                 quantum: Int, maxGap: TimeInterval, connectedSince: Date? = nil) -> Forecast {
        completedInterval = false
        guard (0...100).contains(percent), charging != true, full != true else {
            interrupt()
            forecast = .unavailable
            return forecast
        }
        let previous = last
        if let previous, stamp <= previous.stamp { return forecast }
        last = (stamp, percent)
        guard let previous, previous.stamp >= (connectedSince ?? .distantPast),
              stamp.timeIntervalSince(previous.stamp) <= maxGap,
              percent <= floor + quantum else {
            floor = percent
            falling = false
            forecast = .learning
            return forecast
        }
        if percent > floor || previous.percent > floor {
            floor = min(floor, percent)
            falling = false
            forecast = .learning
            return forecast
        }
        guard percent < 100 else {
            forecast = .unavailable
            return forecast
        }
        let drop = floor - percent
        floor = percent
        falling = falling || drop > 0
        summary.pending.seconds += stamp.timeIntervalSince(previous.stamp)
        summary.pending.drop += drop
        if drop > 0 { summary.pending.falls += 1 }
        if summary.pending.drop >= max(policy.minimumDrop, 2 * quantum),
           summary.pending.falls >= 2, summary.pending.seconds >= policy.minimumDuration {
            summary.recent.append(summary.pending)
            if summary.recent.count > policy.window { summary.recent.removeFirst() }
            summary.pending = Interval()
            completedInterval = true
        }
        forecast = predict(percent: percent, quantum: quantum, knownDischarge: charging == false)
        return forecast
    }

    private func predict(percent: Int, quantum: Int, knownDischarge: Bool) -> Forecast {
        guard percent > quantum else { return .unavailable }
        let recent = summary.recent
        guard (falling || knownDischarge), recent.count == policy.window else { return .learning }
        let rates = recent.map(\.rate)
        guard let slow = rates.min(), let fast = rates.max(), slow > 0,
              fast <= slow * policy.rateTolerance else { return .variable }
        let rate = Double(recent.reduce(0) { $0 + $1.drop }) / recent.reduce(0) { $0 + $1.seconds }
        let projected = summary.pending.seconds * rate
        let observed = Double(summary.pending.drop)
        guard projected / policy.rateTolerance <= observed + Double(quantum),
              observed - Double(quantum) <= projected * policy.rateTolerance else { return .variable }
        return .hours(Double(percent) / rate / 3600)
    }
}
