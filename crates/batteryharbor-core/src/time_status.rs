//! Bluetooth SIG Battery Service 1.1, Battery Time Status (0x2BEE).
//!
//! The characteristic packs flags plus a 24-bit "minutes remaining" value, and optionally one
//! 24-bit duration field per set flag bit. Only the first value is a usable point estimate;
//! the "unknown" and "greater than the maximum" sentinels carry none.

/// How long a Bluetooth reading is trusted when the device reports no time-to-empty.
pub const STALE_AFTER: f64 = 1800.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatteryTimeStatus {
    /// Minutes until empty, or `None` when the device sent a sentinel instead.
    pub minutes: Option<u32>,
    pub charging: bool,
    /// When the value arrived, in the caller's clock.
    pub updated: f64,
}

impl BatteryTimeStatus {
    /// Decodes a 0x2BEE value. `None` when the flags or the length are inconsistent.
    pub fn decode(data: &[u8], updated: f64) -> Option<Self> {
        let flags = *data.first()?;
        if flags & 0xfc != 0 {
            return None;
        }
        let expected = 4 + 3 * flags.count_ones() as usize;
        if data.len() != expected {
            return None;
        }
        let value = u32::from(data[1]) | (u32::from(data[2]) << 8) | (u32::from(data[3]) << 16);
        // Unknown and "greater than the maximum" have no usable point estimate.
        let minutes = if value < 0xff_fffe { Some(value) } else { None };
        Some(Self {
            minutes,
            charging: flags & 2 != 0,
            updated,
        })
    }

    pub fn is_fresh(&self, now: f64) -> bool {
        let age = now - self.updated;
        let lifetime = if self.charging {
            STALE_AFTER
        } else {
            match self.minutes {
                Some(minutes) => STALE_AFTER.min(f64::from(minutes) * 60.0).max(60.0),
                None => STALE_AFTER,
            }
        };
        (0.0..=lifetime).contains(&age)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(bytes: &[u8]) -> Option<BatteryTimeStatus> {
        BatteryTimeStatus::decode(bytes, 0.0)
    }

    #[test]
    fn a_plain_value_is_little_endian_minutes() {
        assert_eq!(status(&[0, 0x34, 0x12, 1]).unwrap().minutes, Some(0x11234));
        assert_eq!(status(&[0, 0, 0, 0]).unwrap().minutes, Some(0));
        assert!(!status(&[0, 60, 0, 0]).unwrap().charging);
    }

    #[test]
    fn set_flags_add_three_bytes_each() {
        let decoded = status(&[1, 60, 0, 0, 4, 0, 0]).unwrap();
        assert_eq!(decoded.minutes, Some(60));
        let decoded = status(&[3, 2, 0, 0, 5, 0, 0, 10, 0, 0]).unwrap();
        assert!(decoded.charging);
    }

    #[test]
    fn the_sentinels_carry_no_estimate() {
        assert_eq!(status(&[0, 255, 255, 255]).unwrap().minutes, None);
        assert_eq!(status(&[0, 254, 255, 255]).unwrap().minutes, None);
        assert_eq!(status(&[0, 253, 255, 255]).unwrap().minutes, Some(0xfffffd));
    }

    #[test]
    fn inconsistent_flags_or_lengths_are_rejected() {
        assert_eq!(
            status(&[2, 30, 0, 0]),
            None,
            "flag bit set without its field"
        );
        assert_eq!(status(&[4, 30, 0, 0]), None, "reserved flag bit");
        assert_eq!(status(&[0, 30, 0, 0, 0]), None, "trailing byte");
        assert_eq!(status(&[]), None);
    }

    #[test]
    fn freshness_follows_the_shorter_of_the_estimate_and_the_stale_limit() {
        let now = 10_000.0;
        let decoded = BatteryTimeStatus::decode(&[0, 60, 0, 0], now).unwrap();
        assert!(
            decoded.is_fresh(now + 1800.0),
            "one hour estimate keeps the full limit"
        );
        assert!(!decoded.is_fresh(now + 1801.0));

        let short = BatteryTimeStatus::decode(&[0, 5, 0, 0], now).unwrap();
        assert!(short.is_fresh(now + 300.0));
        assert!(
            !short.is_fresh(now + 301.0),
            "a five minute estimate expires sooner"
        );

        let tiny = BatteryTimeStatus::decode(&[0, 0, 0, 0], now).unwrap();
        assert!(tiny.is_fresh(now + 60.0), "a floor of one minute");

        let charging = BatteryTimeStatus::decode(&[2, 30, 0, 0, 6, 0, 0], now).unwrap();
        assert!(
            charging.is_fresh(now + 1800.0),
            "charging ignores the estimate"
        );
        assert!(
            !charging.is_fresh(now - 1.0),
            "a timestamp from the future is not fresh"
        );
    }
}
