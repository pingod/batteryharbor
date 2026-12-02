import Foundation

/// Evidence about the radio peripheral, independently of USB receiver presence.
public enum WirelessPeripheralLink: String, Codable, Sendable {
    case unconfirmed
    case online
    case offline
}

/// A cache can still be shown when its value is not confirmed by the latest query.
public enum WirelessReadingAvailability: String, Codable, Sendable {
    case unavailable
    case current
    case cached
}

/// Machine-readable causes; never infer them from the localized status message.
public enum WirelessReadIssue: String, Codable, Sendable {
    case inputMonitoringRequired
    case inputMonitoringDenied
    case interfaceUnavailable
    case unsupportedProtocol
    case noResponse
    case noBatteryLevel
    case waitingForPush
}

struct WirelessReadProblem {
    let issue: WirelessReadIssue
    let message: String

    init(_ issue: WirelessReadIssue, _ message: String) {
        self.issue = issue
        self.message = message
    }
}

/// Ephemeral evidence for one logical device. Cached values are persisted separately;
/// they cannot prove that the peripheral is still online after an unplug or restart.
struct WirelessObservation {
    var link: WirelessPeripheralLink = .unconfirmed
    var hasConfirmedSample = false
    var problem: WirelessReadProblem?
    var sampledSince: Date?

    mutating func updateLink(_ observed: WirelessPeripheralLink) {
        if observed != .online { sampledSince = nil }
        if observed == .offline { hasConfirmedSample = false }
        link = observed
    }

    mutating func update(link observed: WirelessPeripheralLink?, problem: WirelessReadProblem?) {
        if let observed {
            updateLink(observed)
        } else if link != .offline {
            // Silence does not establish a disconnection, nor does it clear one that was observed.
            link = .unconfirmed
        }
        if problem != nil || link != .online { sampledSince = nil }
        self.problem = problem
    }

    func hasUsableSample(_ sample: DeviceSample?, receiverReady: Bool, now: Double, interval: Double) -> Bool {
        guard receiverReady, link != .offline, hasConfirmedSample, let sample, sample.percent != nil else { return false }
        return ReportPolicy.isFresh(sample: sample.updated.timeIntervalSince1970, now: now, interval: interval)
    }

    func readingIsCurrent(_ sample: DeviceSample?, receiverReady: Bool, now: Double, interval: Double) -> Bool {
        link == .online && problem == nil
            && hasUsableSample(sample, receiverReady: receiverReady, now: now, interval: interval)
    }
}
