//! One battery sample decoded from a vendor reply.

/// A single battery reading.
///
/// `charging` / `full` are optional on purpose: several protocols (and the BLE battery
/// level) simply cannot report charge state. `None` means "this source did not tell us",
/// which the UI must render as *absent* rather than as "not charging" — showing
/// "未充电" for a device that may well be plugged in is a false statement, not a display
/// detail.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BatteryReading {
    pub percent: Option<u8>,
    pub charging: Option<bool>,
    pub full: Option<bool>,
    pub approximate: bool,
    pub online: Option<bool>,
    /// The granularity of `percent`, so the UI can show "≈50%" for a 25% step.
    pub percent_step: u8,
}

impl BatteryReading {
    pub fn new(percent: Option<u8>) -> Self {
        Self {
            percent,
            ..Self::default()
        }
    }

    /// Convenience for protocols that report a level and a charge flag but no explicit
    /// "full" bit. `full` stays unknown instead of being guessed from `percent == 100`.
    pub fn from_level(level: u8, charging: bool) -> Option<Self> {
        if level > 100 {
            return None;
        }
        Some(Self {
            percent: Some(level),
            charging: Some(charging),
            percent_step: 1,
            ..Self::default()
        })
    }

    pub fn charge(&self) -> ChargeState {
        ChargeState::new(self.charging, self.full)
    }
}

/// The charge state carried by one reading, collapsed to what the UI can honestly show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeState {
    Charging,
    Full,
    Discharging,
    /// Source cannot report charge state; the UI shows nothing rather than "未充电".
    Unknown,
}

impl ChargeState {
    pub fn new(charging: Option<bool>, full: Option<bool>) -> Self {
        match (charging, full) {
            (Some(true), _) => Self::Charging,
            (_, Some(true)) => Self::Full,
            (Some(false), _) => Self::Discharging,
            (None, Some(false)) => Self::Discharging,
            (None, None) => Self::Unknown,
        }
    }

    /// Chinese label, or `None` when there is nothing honest to show.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Charging => Some("充电中"),
            Self::Full => Some("已充满"),
            Self::Discharging => Some("未充电"),
            Self::Unknown => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_stays_unknown_instead_of_discharging() {
        assert_eq!(ChargeState::new(None, None), ChargeState::Unknown);
        assert_eq!(ChargeState::new(None, None).label(), None);
    }

    #[test]
    fn explicit_full_wins_over_a_discharging_bit() {
        assert_eq!(ChargeState::new(Some(false), Some(true)), ChargeState::Full);
        assert_eq!(
            ChargeState::new(Some(true), Some(true)),
            ChargeState::Charging
        );
    }

    #[test]
    fn level_above_hundred_is_rejected() {
        assert_eq!(BatteryReading::from_level(101, false), None);
        assert_eq!(
            BatteryReading::from_level(100, false).unwrap().percent,
            Some(100)
        );
    }
}
