//! How long ticks take.

use std::collections::VecDeque;
use std::time::Duration;

/// The ticks of one minute.
const PERIOD: u32 = 1200;

/// What happened in the ticks of a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickReport {
    pub average: Duration,
    pub longest: Duration,
    /// How late the latest tick started.
    pub longest_delay: Duration,
}

/// The ticks in [`RecentTicks`], like in vanilla.
const RECENT: usize = 100;

/// How long the last ticks took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecentTicks {
    pub count: usize,
    pub average: Duration,
    /// 50, 95 and 99 percent of the ticks were not longer than this.
    pub percentiles: [Duration; 3],
}

/// Collects the values of the current period.
#[derive(Debug, Default)]
pub struct TickMetrics {
    recent: VecDeque<Duration>,
    ticks: u32,
    total: Duration,
    longest: Duration,
    longest_delay: Duration,
}

impl TickMetrics {
    /// Adds a tick. Returns the report when the period is over.
    pub fn add(&mut self, delay: Duration, duration: Duration) -> Option<TickReport> {
        self.recent.truncate(RECENT - 1);
        self.recent.push_front(duration);
        self.ticks += 1;
        self.total += duration;
        self.longest = self.longest.max(duration);
        self.longest_delay = self.longest_delay.max(delay);
        if self.ticks < PERIOD {
            return None;
        }
        let recent = std::mem::take(&mut self.recent);
        let next = Self {
            recent,
            ..Self::default()
        };
        let period = std::mem::replace(self, next);
        Some(TickReport {
            average: period.total / period.ticks,
            longest: period.longest,
            longest_delay: period.longest_delay,
        })
    }

    /// Returns `None` before the first tick.
    pub fn recent(&self) -> Option<RecentTicks> {
        let mut sorted: Vec<_> = self.recent.iter().copied().collect();
        sorted.sort_unstable();
        let count = sorted.len();
        let percentile = |percent: usize| sorted.get(count * percent / 100).copied();
        let percentiles = [percentile(50)?, percentile(95)?, percentile(99)?];
        Some(RecentTicks {
            count,
            average: sorted.iter().sum::<Duration>() / count as u32,
            percentiles,
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn every_period_has_a_report_of_its_own() {
        let mut metrics = TickMetrics::default();
        for (slow, delay) in [(1202, 70), (2, 0)] {
            for _ in 1..PERIOD {
                assert_eq!(metrics.add(ms(0), ms(2)), None);
            }
            let report = TickReport {
                average: ms(2) + ms(slow - 2) / PERIOD,
                longest: ms(slow),
                longest_delay: ms(delay),
            };
            assert_eq!(metrics.add(ms(delay), ms(slow)), Some(report));
        }
    }

    #[test]
    fn only_the_last_ticks_are_recent() {
        let mut metrics = TickMetrics::default();
        assert_eq!(metrics.recent(), None);
        metrics.add(ms(0), ms(7));
        let single = metrics.recent().expect("a tick");
        assert_eq!((single.count, single.average), (1, ms(7)));
        assert_eq!(single.percentiles, [ms(7); 3]);

        // In any order.
        for number in 1..=100 {
            metrics.add(ms(0), ms(number * 37 % 101));
        }
        let recent = metrics.recent().expect("ticks");
        assert_eq!(recent.count, 100);
        assert_eq!(recent.average, ms(5050) / 100);
        assert_eq!(recent.percentiles, [ms(51), ms(96), ms(100)]);
    }
}
