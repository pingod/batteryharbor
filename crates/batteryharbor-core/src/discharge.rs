//! A bounded, per-battery discharge model.
//!
//! Only [`Summary`] crosses launches. A connection's ends must be observed in the same
//! process before elapsed time can count, which is what `connected_since` enforces.

/// Tuning knobs for the estimator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Policy {
    pub window: usize,
    pub minimum_drop: u8,
    pub minimum_duration: f64,
    pub rate_tolerance: f64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            window: 3,
            minimum_drop: 5,
            minimum_duration: 900.0,
            rate_tolerance: 1.5,
        }
    }
}

/// One completed stretch of monotone discharge.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Interval {
    pub drop: i32,
    pub seconds: f64,
    pub falls: u32,
}

impl Interval {
    pub fn rate(&self) -> f64 {
        if self.seconds > 0.0 {
            f64::from(self.drop) / self.seconds
        } else {
            0.0
        }
    }
}

/// The part of the model that survives a restart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub recent: Vec<Interval>,
    pub pending: Interval,
}

impl Summary {
    pub fn has_observations(&self) -> bool {
        !self.recent.is_empty() || self.pending.seconds > 0.0
    }
}

/// What the UI may say about the remaining runtime.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Forecast {
    /// Not enough evidence yet.
    Learning,
    /// The evidence contradicts itself.
    Variable,
    /// No estimate can be made (charging, full, or too low to measure).
    Unavailable,
    /// Hours remaining.
    Hours(f64),
}

#[derive(Debug, Clone)]
pub struct DischargeEstimator {
    pub summary: Summary,
    pub forecast: Forecast,
    pub completed_interval: bool,
    policy: Policy,
    last: Option<(f64, i32)>,
    floor: i32,
    falling: bool,
}

impl DischargeEstimator {
    pub fn new(summary: Summary, policy: Policy) -> Self {
        let mut summary = summary;
        if summary.recent.len() > policy.window {
            let excess = summary.recent.len() - policy.window;
            summary.recent.drain(..excess);
        }
        Self {
            summary,
            forecast: Forecast::Learning,
            completed_interval: false,
            policy,
            last: None,
            floor: 0,
            falling: false,
        }
    }

    /// The current session's continuity is gone: forget the previous point and the forecast.
    pub fn interrupt(&mut self) {
        self.last = None;
        self.falling = false;
        self.forecast = Forecast::Learning;
        self.completed_interval = false;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn observe(
        &mut self,
        percent: i32,
        at: f64,
        charging: Option<bool>,
        full: Option<bool>,
        quantum: u8,
        max_gap: f64,
        connected_since: Option<f64>,
    ) -> Forecast {
        self.completed_interval = false;
        if !(0..=100).contains(&percent) || charging == Some(true) || full == Some(true) {
            self.interrupt();
            self.forecast = Forecast::Unavailable;
            return self.forecast;
        }
        let previous = self.last;
        if let Some((previous_at, _)) = previous {
            if at <= previous_at {
                return self.forecast;
            }
        }
        self.last = Some((at, percent));

        let quantum = i32::from(quantum);
        let Some((previous_at, previous_percent)) = previous else {
            self.floor = percent;
            self.falling = false;
            self.forecast = Forecast::Learning;
            return self.forecast;
        };
        let connected_since = connected_since.unwrap_or(f64::NEG_INFINITY);
        if previous_at < connected_since
            || at - previous_at > max_gap
            || percent > self.floor + quantum
        {
            self.floor = percent;
            self.falling = false;
            self.forecast = Forecast::Learning;
            return self.forecast;
        }
        if percent > self.floor || previous_percent > self.floor {
            self.floor = self.floor.min(percent);
            self.falling = false;
            self.forecast = Forecast::Learning;
            return self.forecast;
        }
        if percent >= 100 {
            self.forecast = Forecast::Unavailable;
            return self.forecast;
        }

        let drop = self.floor - percent;
        self.floor = percent;
        self.falling = self.falling || drop > 0;
        self.summary.pending.seconds += at - previous_at;
        self.summary.pending.drop += drop;
        if drop > 0 {
            self.summary.pending.falls += 1;
        }
        if self.summary.pending.drop >= i32::from(self.policy.minimum_drop.max(2 * quantum as u8))
            && self.summary.pending.falls >= 2
            && self.summary.pending.seconds >= self.policy.minimum_duration
        {
            self.summary.recent.push(self.summary.pending);
            if self.summary.recent.len() > self.policy.window {
                self.summary.recent.remove(0);
            }
            self.summary.pending = Interval::default();
            self.completed_interval = true;
        }
        self.forecast = self.predict(percent, quantum, charging == Some(false));
        self.forecast
    }

    fn predict(&self, percent: i32, quantum: i32, known_discharge: bool) -> Forecast {
        if percent <= quantum {
            return Forecast::Unavailable;
        }
        let recent = &self.summary.recent;
        if !(self.falling || known_discharge) || recent.len() != self.policy.window {
            return Forecast::Learning;
        }
        let rates: Vec<f64> = recent.iter().map(Interval::rate).collect();
        let slow = rates.iter().copied().fold(f64::INFINITY, f64::min);
        let fast = rates.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if slow <= 0.0 || fast > slow * self.policy.rate_tolerance {
            return Forecast::Variable;
        }
        let total_drop: i32 = recent.iter().map(|interval| interval.drop).sum();
        let total_seconds: f64 = recent.iter().map(|interval| interval.seconds).sum();
        let rate = f64::from(total_drop) / total_seconds;
        let projected = self.summary.pending.seconds * rate;
        let observed = f64::from(self.summary.pending.drop);
        let quantum = f64::from(quantum);
        if projected / self.policy.rate_tolerance > observed + quantum
            || observed - quantum > projected * self.policy.rate_tolerance
        {
            return Forecast::Variable;
        }
        Forecast::Hours(f64::from(percent) / rate / 3600.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Harness {
        model: DischargeEstimator,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                model: DischargeEstimator::new(Summary::default(), Policy::default()),
            }
        }

        fn read(
            &mut self,
            level: i32,
            minute: i32,
            step: u8,
            charging: Option<bool>,
            since: Option<f64>,
        ) -> Forecast {
            self.model.observe(
                level,
                f64::from(minute) * 60.0,
                charging,
                None,
                step,
                3601.0,
                since,
            )
        }
    }

    #[test]
    fn learning_bounded_window_and_continuity() {
        let mut harness = Harness::new();
        for hour in 0..=30 {
            let result = harness.read(95 - hour, hour * 60, 1, Some(false), None);
            if hour < 15 {
                assert_eq!(result, Forecast::Learning, "hour {hour}");
            }
            if hour >= 15 {
                assert_eq!(result, Forecast::Hours(f64::from(95 - hour)), "hour {hour}");
            }
        }
        assert_eq!(harness.model.summary.recent.len(), 3);
        let saved = harness.model.summary.clone();
        for _ in 0..100 {
            harness.read(65, 1800, 1, Some(false), None);
        }
        harness.read(80, 1, 1, Some(false), None);
        assert_eq!(
            harness.model.summary, saved,
            "non-monotone reads do not enter the summary"
        );

        let new_session = 1830.0 * 60.0;
        assert_eq!(
            harness.read(42, 1860, 1, Some(false), Some(new_session)),
            Forecast::Learning
        );
        assert_eq!(harness.model.summary, saved);
        assert_eq!(
            harness.read(30, 2500, 1, Some(false), None),
            Forecast::Learning
        );
        assert_eq!(harness.model.summary, saved);
        assert_eq!(
            harness.read(30, 2501, 1, Some(true), None),
            Forecast::Unavailable
        );
        assert_eq!(harness.read(40, 2510, 1, None, None), Forecast::Learning);
        assert_eq!(harness.read(40, 2570, 1, None, None), Forecast::Learning);
        assert_eq!(harness.read(39, 2630, 1, None, None), Forecast::Hours(39.0));
    }

    #[test]
    fn rebounds_and_unexpected_plateaus() {
        let mut harness = Harness::new();
        for minute in 0..60 {
            harness.read(55 + minute % 2, minute, 1, Some(false), None);
        }
        assert!(harness.model.summary.recent.is_empty());
        assert_eq!(harness.model.summary.pending.drop, 0);

        harness.model.interrupt();
        for hour in 0..=15 {
            harness.read(87 - hour, (hour + 1) * 60, 1, Some(false), None);
        }
        assert_eq!(harness.model.forecast, Forecast::Hours(72.0));
        for hour in 17..=22 {
            harness.read(72, hour * 60, 1, Some(false), None);
        }
        assert_eq!(harness.model.forecast, Forecast::Variable);
        assert_eq!(harness.read(95, 23 * 60, 1, None, None), Forecast::Learning);
    }

    fn median(mut values: Vec<f64>) -> f64 {
        values.sort_by(|left, right| left.partial_cmp(right).unwrap());
        let middle = values.len() / 2;
        if values.len().is_multiple_of(2) {
            (values[middle - 1] + values[middle]) / 2.0
        } else {
            values[middle]
        }
    }

    #[test]
    fn quantized_discharge_replay() {
        let mut harness = Harness::new();
        let mut errors = Vec::new();
        let mut eligible = 0;
        for tick in 0..=200 {
            let truth = 100.0 - f64::from(tick) * 0.5;
            let level = ((truth / 5.0).round() as i32) * 5;
            let result = harness.read(level, tick * 15, 5, Some(false), None);
            if level <= 0 || level >= 100 {
                continue;
            }
            eligible += 1;
            if let Forecast::Hours(estimate) = result {
                errors.push((estimate - truth / 2.0).abs());
            }
        }
        assert_eq!(eligible, 190);
        assert_eq!(errors.len(), 110);
        assert!((median(errors) - 0.625).abs() < 0.000_001);
    }

    #[test]
    fn adapts_after_a_load_change() {
        let mut harness = Harness::new();
        let mut post_switch_errors = Vec::new();
        let mut eligible = 0;
        for tick in 0..=128 {
            let hour = f64::from(tick) / 4.0;
            let level =
                (100.0 - 2.0 * hour.min(20.0) - 5.0 * (hour - 20.0).max(0.0)).round() as i32;
            let result = harness.read(level, tick * 15, 1, Some(false), None);
            if hour > 20.0 && level > 0 {
                eligible += 1;
                if let Forecast::Hours(estimate) = result {
                    post_switch_errors.push((estimate - (32.0 - hour)).abs());
                }
            }
        }
        assert_eq!(eligible, 47);
        assert_eq!(post_switch_errors.len(), 37);
        assert!((median(post_switch_errors) - 0.05).abs() < 0.000_001);
    }

    #[test]
    fn a_compatible_window_change_keeps_the_newest_intervals() {
        let mut baseline = Harness::new();
        for hour in 0..=24 {
            baseline.read(92 - hour, hour * 60, 1, Some(false), None);
        }
        let summary = baseline.model.summary.clone();
        let candidate = DischargeEstimator::new(
            summary.clone(),
            Policy {
                window: 2,
                ..Policy::default()
            },
        );
        assert_eq!(
            candidate.summary.recent,
            summary.recent[summary.recent.len() - 2..]
        );
        assert_eq!(candidate.summary.pending, summary.pending);
        assert_eq!(baseline.model.summary.recent.len(), 3);
    }
}
