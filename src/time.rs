//! Time zones, from data that is built in.

use jiff::tz::TimeZone;

/// Only names from the IANA database: `UTC+7` and the like have no summer time
/// and mean different things to different people.
pub fn zone(name: &str) -> Option<TimeZone> {
    TimeZone::get(name.trim()).ok()
}

/// `20261226-174501`, which sorts by time.
pub fn stamp(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds).map_or_else(
        |_| seconds.to_string(),
        |at| at.strftime("%Y%m%d-%H%M%S").to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_and_stamps() {
        assert!(zone("Asia/Ho_Chi_Minh").is_some() && zone("Mars/Olympus").is_none());
        assert_eq!(stamp(0), "19700101-000000");
    }
}
