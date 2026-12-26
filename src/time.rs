//! Time zones, from data that is built in.

use jiff::tz::TimeZone;

/// A name of the IANA database, its city alone, or a fixed distance to UTC.
pub fn zone(name: &str) -> Option<TimeZone> {
    let name = name.trim().replace(' ', "_");
    if let Ok(zone) = TimeZone::get(&name) {
        return Some(zone);
    }
    if let Some(offset) = offset(&name) {
        return Some(offset);
    }
    let city = |full: &str| {
        full.rsplit_once('/')
            .is_some_and(|(_, city)| city.eq_ignore_ascii_case(&name))
    };
    let mut found = jiff::tz::db()
        .available()
        .map(|full| full.to_string())
        .filter(|full| city(full));
    let only = found.next()?;
    found.next().is_none().then(|| TimeZone::get(&only).ok())?
}

/// `UTC+7`, `GMT-3` or `UTC+05:30`.
fn offset(name: &str) -> Option<TimeZone> {
    let name = name.to_ascii_uppercase();
    let rest = name
        .strip_prefix("UTC")
        .or_else(|| name.strip_prefix("GMT"))?;
    let (sign, rest) = match rest.split_at_checked(1)? {
        ("+", rest) => (1, rest),
        ("-", rest) => (-1, rest),
        _ => return None,
    };
    let (hours, minutes) = rest.split_once(':').unwrap_or((rest, "0"));
    let (hours, minutes): (u8, u8) = (hours.parse().ok()?, minutes.parse().ok()?);
    if hours > 14 || minutes > 59 {
        return None;
    }
    let seconds = sign * (i32::from(hours) * 3600 + i32::from(minutes) * 60);
    Some(TimeZone::fixed(
        jiff::tz::Offset::from_seconds(seconds).ok()?,
    ))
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
        assert_eq!(zone("tokyo").unwrap().iana_name(), Some("Asia/Tokyo"));
        assert!(zone("UTC+9").is_some() && zone("gmt-3:30").is_some());
        assert!(zone("UTC+99").is_none() && zone("UTC9").is_none() && zone("").is_none());
        assert_eq!(stamp(0), "19700101-000000");
    }
}
