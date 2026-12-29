//! How long ticks take.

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

/// Collects the values of the current period.
#[derive(Debug, Default)]
pub struct TickMetrics {
    ticks: u32,
    total: Duration,
    longest: Duration,
    longest_delay: Duration,
}

impl TickMetrics {
    /// Adds a tick. Returns the report when the period is over.
    pub fn add(&mut self, delay: Duration, duration: Duration) -> Option<TickReport> {
        self.ticks += 1;
        self.total += duration;
        self.longest = self.longest.max(duration);
        self.longest_delay = self.longest_delay.max(delay);
        if self.ticks < PERIOD {
            return None;
        }
        let period = std::mem::take(self);
        Some(TickReport {
            average: period.total / period.ticks,
            longest: period.longest,
            longest_delay: period.longest_delay,
        })
    }
}

#[cfg(test)]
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
}
