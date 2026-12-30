use crate::DAY;

/// Unix milliseconds of `2026-12-29`, `2026-12-29T20:46:01` or
/// `2026-12-29T20:46:01.123Z`, all taken as UTC.
pub(crate) fn millis(text: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        text.get(range).filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    if text.get(4..5)? != "-" || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let of_day = if text.len() == 10 {
        0
    } else {
        // Another zone would be a mistake here.
        if text.get(10..11)? != "T" || text[11..].contains(['+', '-']) {
            return None;
        }
        (number(11..13)? * 60 + number(14..16)?) * 60 + number(17..19)?
    };
    // Days since 1970, with years that begin in March.
    let y = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + of_year - 719_468;
    Some(days * DAY + of_day * 1000)
}

/// The year of a time.
pub(crate) fn year(at: i64) -> i64 {
    let near = 1970 + at.div_euclid(DAY) * 400 / 146_097;
    (near - 1..=near + 1).rev().find(|y| millis(&format!("{y:04}-01-01")).is_some_and(|t| t <= at)).unwrap_or(near)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(millis("1970-01-01"), Some(0));
        assert_eq!(millis("2026-12-28T00:00:00.000"), Some(1_798_416_000_000));
        assert_eq!(millis("2026-12-27T20:00:00Z"), Some(1_798_401_600_000));
        for bad in ["", "2026", "2026-13-01", "12/29/2026", "2026-12-27T15:00:00-05:00", "2026-12-27 15:00:00"] {
            assert_eq!(millis(bad), None, "{bad}");
        }
        for (at, y) in [("2026-01-01", 2026), ("2025-12-31T23:59:59", 2025), ("2000-02-29", 2000), ("1990-01-02", 1990)]
        {
            assert_eq!(year(millis(at).unwrap()), y);
        }
    }
}
