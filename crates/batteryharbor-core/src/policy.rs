//! Reporting cadence and freshness rules, shared by the engine and the UI.

/// The default reporting interval: one hour.
pub const DEFAULT_INTERVAL: f64 = 3600.0;
/// The only intervals the settings surface offers.
pub const ALLOWED_INTERVALS: [f64; 4] = [1800.0, 3600.0, 7200.0, 10800.0];
/// A reading stays usable for the interval plus this grace period.
pub const FRESHNESS_GRACE: f64 = 180.0;
/// How soon an empty pass is retried, and the ceiling for the backoff.
pub const RETRY_DELAY: f64 = 60.0;
pub const MAX_RETRY_DELAY: f64 = 120.0;

/// Clamps an arbitrary configured value to one of [`ALLOWED_INTERVALS`], falling back to the
/// one-hour default for anything else (including "not configured").
pub fn interval(value: Option<f64>) -> f64 {
    match value {
        Some(candidate) if ALLOWED_INTERVALS.contains(&candidate) => candidate,
        _ => DEFAULT_INTERVAL,
    }
}

pub fn is_fresh(sample: f64, now: f64, interval_value: f64) -> bool {
    sample > 0.0
        && sample <= now
        && now - sample <= interval(Some(interval_value)) + FRESHNESS_GRACE
}

pub fn query_due(
    previous: f64,
    now: f64,
    interval_value: f64,
    forced: bool,
    new_receiver: bool,
) -> bool {
    forced
        || new_receiver
        || previous <= 0.0
        || now < previous
        || now - previous >= interval(Some(interval_value))
}

/// Next query time for one receiver. A reading earns the full interval (plus jitter so a
/// multi-device house does not query everything on the same second); an empty pass retries
/// soon, with a bounded backoff, so a device that wakes up shows up without a tight loop.
pub fn next_due(now: f64, produced: bool, failures: u32, interval_value: f64, jitter: f64) -> f64 {
    let span = interval(Some(interval_value));
    if produced {
        return now + span + jitter.clamp(0.0, span);
    }
    let backoff = RETRY_DELAY * f64::from(failures.max(1));
    now + backoff.clamp(RETRY_DELAY, MAX_RETRY_DELAY.min(span))
}

/// Chinese label for the settings picker.
pub fn label(interval_value: f64) -> &'static str {
    match interval(Some(interval_value)) as u32 {
        1800 => "30 分钟",
        7200 => "2 小时",
        10800 => "3 小时",
        _ => "1 小时",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_offered_intervals_are_accepted() {
        assert_eq!(interval(None), 3600.0, "one hour default");
        assert_eq!(
            interval(Some(5400.0)),
            3600.0,
            "unoffered interval falls back"
        );
        assert_eq!(interval(Some(1800.0)), 1800.0);
        assert_eq!(interval(Some(7200.0)), 7200.0);
        assert_eq!(interval(Some(10800.0)), 10800.0);
    }

    #[test]
    fn freshness_includes_the_grace_and_rejects_rollback() {
        assert!(
            is_fresh(1000.0, 8000.0, 7200.0),
            "two hour sample remains visible"
        );
        assert!(
            !is_fresh(1000.0, 11981.0, 10800.0),
            "stale sample disappears after grace"
        );
        assert!(
            !is_fresh(1000.0, 999.0, 3600.0),
            "clock rollback cannot make old reading fresh"
        );
        assert!(!is_fresh(0.0, 1.0, 3600.0), "no sample is never fresh");
    }

    #[test]
    fn the_query_schedule() {
        assert!(!query_due(1000.0, 2799.0, 1800.0, false, false));
        assert!(query_due(1000.0, 2800.0, 1800.0, false, false));
        assert!(query_due(1000.0, 1001.0, 10800.0, true, false));
        assert!(query_due(1000.0, 1001.0, 10800.0, false, true));
        assert!(
            query_due(1000.0, 999.0, 3600.0, false, false),
            "rollback forces a query"
        );
        assert!(query_due(1000.0, 3000.0, 1800.0, false, false));
        assert!(!query_due(1000.0, 3000.0, 3600.0, false, false));
    }

    #[test]
    fn a_reading_earns_the_full_interval() {
        assert_eq!(next_due(1000.0, true, 0, 3600.0, 0.0), 4600.0);
    }

    #[test]
    fn jitter_never_exceeds_the_interval() {
        assert_eq!(next_due(1000.0, true, 0, 3600.0, 99999.0), 8200.0);
        assert_eq!(next_due(1000.0, true, 0, 3600.0, 30.0), 4630.0);
    }

    #[test]
    fn an_empty_pass_retries_soon_and_backs_off_with_a_cap() {
        assert_eq!(next_due(1000.0, false, 1, 3600.0, 0.0), 1060.0);
        assert_eq!(next_due(1000.0, false, 2, 3600.0, 0.0), 1120.0);
        assert_eq!(
            next_due(1000.0, false, 40, 3600.0, 0.0),
            1120.0,
            "backoff is capped"
        );
        assert_eq!(next_due(1000.0, false, 40, 1800.0, 0.0), 1120.0);
        // A zero failure count still retries after one delay, never immediately.
        assert_eq!(next_due(1000.0, false, 0, 3600.0, 0.0), 1060.0);
    }

    #[test]
    fn interval_labels() {
        assert_eq!(label(1800.0), "30 分钟");
        assert_eq!(label(3600.0), "1 小时");
        assert_eq!(label(7200.0), "2 小时");
        assert_eq!(label(10800.0), "3 小时");
        assert_eq!(
            label(5400.0),
            "1 小时",
            "unoffered values read as the default"
        );
    }
}
