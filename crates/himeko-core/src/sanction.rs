//! The speech penalty ladder. It only ever silences speech.

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Seconds of silence for each offence in a row. The last repeats.
pub const LADDER: [i64; 7] = [MINUTE, 10 * MINUTE, HOUR, DAY, 7 * DAY, 30 * DAY, 365 * DAY];

/// Clean time after a penalty ends that wipes the history.
pub const DEFAULT_CLEAN: i64 = 7 * DAY;

/// Stored for each user. Times are Unix seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Record {
    pub offences: u32,
    pub until: i64,
}

impl Record {
    pub const fn is_silenced(self, now: i64) -> bool {
        self.offences > 0 && now < self.until
    }

    /// The history as it counts now.
    pub const fn current(self, now: i64, clean: i64) -> Self {
        if self.offences > 0 && now >= self.until.saturating_add(clean) {
            Self {
                offences: 0,
                until: 0,
            }
        } else {
            self
        }
    }

    /// One more offence. What arrives during a penalty is dropped unheard and
    /// does not raise it.
    pub fn offend(self, now: i64, clean: i64) -> Self {
        if self.is_silenced(now) {
            return self;
        }
        let offences = self.current(now, clean).offences.saturating_add(1);
        let step = usize::try_from(offences - 1)
            .unwrap_or(usize::MAX)
            .min(LADDER.len() - 1);
        Self {
            offences,
            until: now.saturating_add(LADDER[step]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_offence_climbs_and_the_top_is_one_year() {
        let mut record = Record::default();
        let mut now = 1_000_000;
        let mut lengths = Vec::new();
        for _ in 0..9 {
            record = record.offend(now, DEFAULT_CLEAN);
            lengths.push(record.until - now);
            now = record.until;
        }
        let expected = [
            60, 600, 3600, 86_400, 604_800, 2_592_000, 31_536_000, 31_536_000, 31_536_000,
        ];
        assert_eq!(lengths, expected);
    }

    #[test]
    fn seven_clean_days_after_the_end_reset_the_history() {
        let record = Record::default()
            .offend(0, DEFAULT_CLEAN)
            .offend(100, DEFAULT_CLEAN);
        assert_eq!((record.offences, record.until), (2, 700));
        let last = 700 + DEFAULT_CLEAN - 1;
        assert_eq!(record.offend(last, DEFAULT_CLEAN).offences, 3);
        assert_eq!(record.offend(last + 1, DEFAULT_CLEAN).offences, 1);
        assert_eq!(record.current(last + 1, DEFAULT_CLEAN), Record::default());
    }

    #[test]
    fn a_running_penalty_is_not_raised() {
        let record = Record::default().offend(0, DEFAULT_CLEAN);
        assert_eq!(record.offend(30, DEFAULT_CLEAN), record);
        assert!(record.is_silenced(59) && !record.is_silenced(60));
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        let record = Record {
            offences: u32::MAX,
            until: i64::MAX - 1,
        };
        let next = record.offend(i64::MAX - 1, DEFAULT_CLEAN);
        assert_eq!((next.offences, next.until), (u32::MAX, i64::MAX));
    }
}
