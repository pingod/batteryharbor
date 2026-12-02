//! Evidence about a wireless peripheral, separate from whether its receiver is plugged in.
//!
//! A receiver can be present while the device paired to it is asleep, and a cached
//! percentage can survive a restart without proving the device is still there. The engine
//! keeps one [`WirelessObservation`] per logical device and the UI reads the resulting
//! [`WirelessReadingAvailability`], so "80 %" is only ever shown as current when the latest
//! query confirmed it.

use crate::policy;
use crate::reading::BatteryReading;

/// Evidence about the radio peripheral, independent of receiver presence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WirelessPeripheralLink {
    /// No reply and no observed disconnection: the link state is simply not known.
    #[default]
    Unconfirmed,
    Online,
    Offline,
}

impl WirelessPeripheralLink {
    /// The Swift raw value, which the support JSON already used and a saved report keeps.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unconfirmed => "unconfirmed",
            Self::Online => "online",
            Self::Offline => "offline",
        }
    }
}

/// A cache can still be shown when its value is not confirmed by the latest query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WirelessReadingAvailability {
    Unavailable,
    Current,
    Cached,
}

impl WirelessReadingAvailability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::Current => "current",
            Self::Cached => "cached",
        }
    }
}

/// Machine-readable causes; never infer them from a localized status message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WirelessReadIssue {
    InputMonitoringRequired,
    InputMonitoringDenied,
    InterfaceUnavailable,
    UnsupportedProtocol,
    NoResponse,
    NoBatteryLevel,
    WaitingForPush,
}

impl WirelessReadIssue {
    /// The Swift raw value. Never the localized status message: a report keeps the machine
    /// name so it can be grouped even when the wording changes.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InputMonitoringRequired => "inputMonitoringRequired",
            Self::InputMonitoringDenied => "inputMonitoringDenied",
            Self::InterfaceUnavailable => "interfaceUnavailable",
            Self::UnsupportedProtocol => "unsupportedProtocol",
            Self::NoResponse => "noResponse",
            Self::NoBatteryLevel => "noBatteryLevel",
            Self::WaitingForPush => "waitingForPush",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WirelessReadProblem {
    pub issue: WirelessReadIssue,
    pub message: String,
}

impl WirelessReadProblem {
    pub fn new(issue: WirelessReadIssue, message: impl Into<String>) -> Self {
        Self {
            issue,
            message: message.into(),
        }
    }
}

/// One battery sample with the time it was taken. Seconds since the Unix epoch, matching the
/// policy module.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceSample {
    pub percent: Option<u8>,
    pub charging: Option<bool>,
    pub full: Option<bool>,
    pub approximate: bool,
    pub percent_step: u8,
    pub updated: f64,
}

impl DeviceSample {
    pub fn new(reading: &BatteryReading, updated: f64) -> Self {
        Self {
            percent: reading.percent,
            charging: reading.charging,
            full: reading.full,
            approximate: reading.approximate,
            percent_step: reading.percent_step,
            updated,
        }
    }
}

/// Ephemeral evidence for one logical device. Cached values are persisted separately; they
/// cannot prove that the peripheral is still online after an unplug or restart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WirelessObservation {
    pub link: WirelessPeripheralLink,
    pub has_confirmed_sample: bool,
    pub problem: Option<WirelessReadProblem>,
    pub sampled_since: Option<f64>,
}

impl WirelessObservation {
    pub fn update_link(&mut self, observed: WirelessPeripheralLink) {
        if observed != WirelessPeripheralLink::Online {
            self.sampled_since = None;
        }
        if observed == WirelessPeripheralLink::Offline {
            self.has_confirmed_sample = false;
        }
        self.link = observed;
    }

    pub fn update(
        &mut self,
        observed: Option<WirelessPeripheralLink>,
        problem: Option<WirelessReadProblem>,
    ) {
        if let Some(observed) = observed {
            self.update_link(observed);
        } else if self.link != WirelessPeripheralLink::Offline {
            // Silence does not establish a disconnection, nor does it clear one that was
            // observed.
            self.link = WirelessPeripheralLink::Unconfirmed;
        }
        if problem.is_some() || self.link != WirelessPeripheralLink::Online {
            self.sampled_since = None;
        }
        self.problem = problem;
    }

    pub fn has_usable_sample(
        &self,
        sample: Option<&DeviceSample>,
        receiver_ready: bool,
        now: f64,
        interval: f64,
    ) -> bool {
        let Some(sample) = sample else {
            return false;
        };
        receiver_ready
            && self.link != WirelessPeripheralLink::Offline
            && self.has_confirmed_sample
            && sample.percent.is_some()
            && policy::is_fresh(sample.updated, now, interval)
    }

    pub fn reading_is_current(
        &self,
        sample: Option<&DeviceSample>,
        receiver_ready: bool,
        now: f64,
        interval: f64,
    ) -> bool {
        self.link == WirelessPeripheralLink::Online
            && self.problem.is_none()
            && self.has_usable_sample(sample, receiver_ready, now, interval)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_000_000.0;
    const INTERVAL: f64 = 3600.0;

    fn sample(percent: Option<u8>, updated: f64) -> DeviceSample {
        DeviceSample {
            percent,
            charging: None,
            full: None,
            approximate: false,
            percent_step: 1,
            updated,
        }
    }

    fn online() -> WirelessObservation {
        WirelessObservation {
            link: WirelessPeripheralLink::Online,
            has_confirmed_sample: true,
            ..WirelessObservation::default()
        }
    }

    #[test]
    fn a_fresh_confirmed_online_sample_is_current() {
        let observation = online();
        let sample = sample(Some(80), NOW - 60.0);
        assert!(observation.has_usable_sample(Some(&sample), true, NOW, INTERVAL));
        assert!(observation.reading_is_current(Some(&sample), true, NOW, INTERVAL));
    }

    #[test]
    fn a_stale_sample_is_usable_but_not_current() {
        let observation = online();
        let sample = sample(Some(80), NOW - INTERVAL - policy::FRESHNESS_GRACE - 1.0);
        assert!(!observation.has_usable_sample(Some(&sample), true, NOW, INTERVAL));
        assert!(!observation.reading_is_current(Some(&sample), true, NOW, INTERVAL));
    }

    #[test]
    fn an_offline_link_invalidates_the_confirmed_sample() {
        let mut observation = online();
        observation.update_link(WirelessPeripheralLink::Offline);
        assert!(!observation.has_confirmed_sample);
        let stale = sample(Some(80), NOW - 60.0);
        assert!(!observation.has_usable_sample(Some(&stale), true, NOW, INTERVAL));
    }

    #[test]
    fn silence_downgrades_online_but_never_clears_offline() {
        let mut observation = online();
        observation.update(None, None);
        assert_eq!(observation.link, WirelessPeripheralLink::Unconfirmed);

        observation.update(Some(WirelessPeripheralLink::Offline), None);
        observation.update(None, None);
        assert_eq!(observation.link, WirelessPeripheralLink::Offline);
    }

    #[test]
    fn a_problem_clears_the_sampled_since_marker() {
        let mut observation = online();
        observation.sampled_since = Some(NOW);
        observation.update(
            None,
            Some(WirelessReadProblem::new(
                WirelessReadIssue::NoResponse,
                "no reply",
            )),
        );
        assert_eq!(observation.sampled_since, None);
        assert_eq!(
            observation.problem.as_ref().map(|problem| problem.issue),
            Some(WirelessReadIssue::NoResponse)
        );
    }

    #[test]
    fn going_online_keeps_sampled_since_and_leaving_online_clears_it() {
        let mut observation = online();
        observation.sampled_since = Some(NOW);
        observation.update_link(WirelessPeripheralLink::Online);
        assert_eq!(observation.sampled_since, Some(NOW));

        observation.update_link(WirelessPeripheralLink::Unconfirmed);
        assert_eq!(observation.sampled_since, None);
    }

    #[test]
    fn an_online_link_with_a_problem_is_not_current() {
        let mut observation = online();
        observation.problem = Some(WirelessReadProblem::new(
            WirelessReadIssue::NoBatteryLevel,
            "level missing",
        ));
        let sample = sample(Some(80), NOW - 60.0);
        assert!(observation.has_usable_sample(Some(&sample), true, NOW, INTERVAL));
        assert!(!observation.reading_is_current(Some(&sample), true, NOW, INTERVAL));
    }

    #[test]
    fn a_receiver_that_is_not_ready_or_a_sample_without_a_percent_is_not_usable() {
        let observation = online();
        let level = sample(Some(80), NOW - 60.0);
        assert!(!observation.has_usable_sample(Some(&level), false, NOW, INTERVAL));

        let no_level = sample(None, NOW - 60.0);
        assert!(!observation.has_usable_sample(Some(&no_level), true, NOW, INTERVAL));
        assert!(!observation.has_usable_sample(None, true, NOW, INTERVAL));
    }

    #[test]
    fn a_reading_becomes_a_sample_with_its_timestamp() {
        let mut reading = BatteryReading::new(Some(55));
        reading.approximate = true;
        reading.percent_step = 5;
        let sample = DeviceSample::new(&reading, NOW);
        assert_eq!(sample.percent, Some(55));
        assert!(sample.approximate);
        assert_eq!(sample.percent_step, 5);
        assert_eq!(sample.updated, NOW);
    }
}
