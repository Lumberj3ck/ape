//! Dates in the format language that daily notes and templates use, such as `YYYY-MM-DD`.

use jiff::ZonedDateTime;

const TOKENS: [&str; 22] = [
    "YYYY", "YY", "MMMM", "MMM", "MM", "Mo", "M", "DDDD", "DD", "Do", "D", "dddd", "ddd", "HH", "H", "hh", "h", "mm", "ss", "WW", "A", "a",
];

pub fn format(now: &ZonedDateTime, pattern: &str) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if c == '['
            && let Some(end) = rest.find(']')
        {
            out.push_str(&rest[1..end]);
            rest = &rest[end + 1..];
        } else if let Some(token) = TOKENS.iter().find(|t| rest.starts_with(**t)) {
            out.push_str(&value(now, token));
            rest = &rest[token.len()..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

fn value(now: &ZonedDateTime, token: &str) -> String {
    let ordinal = |n: i8| {
        let end = match (n % 10, n % 100) {
            (_, 11..=13) => "th",
            (1, _) => "st",
            (2, _) => "nd",
            (3, _) => "rd",
            _ => "th",
        };
        format!("{n}{end}")
    };
    let hour12 = (now.hour() + 11) % 12 + 1;
    match token {
        "YYYY" => format!("{:04}", now.year()),
        "YY" => format!("{:02}", now.year() % 100),
        "MMMM" => now.strftime("%B").to_string(),
        "MMM" => now.strftime("%b").to_string(),
        "MM" => format!("{:02}", now.month()),
        "Mo" => ordinal(now.month()),
        "M" => now.month().to_string(),
        "DDDD" => format!("{:03}", now.day_of_year()),
        "DD" => format!("{:02}", now.day()),
        "Do" => ordinal(now.day()),
        "D" => now.day().to_string(),
        "dddd" => now.strftime("%A").to_string(),
        "ddd" => now.strftime("%a").to_string(),
        "HH" => format!("{:02}", now.hour()),
        "H" => now.hour().to_string(),
        "hh" => format!("{hour12:02}"),
        "h" => hour12.to_string(),
        "mm" => format!("{:02}", now.minute()),
        "ss" => format!("{:02}", now.second()),
        "WW" => format!("{:02}", now.date().iso_week_date().week()),
        "A" => if now.hour() < 12 { "AM" } else { "PM" }.into(),
        _ => if now.hour() < 12 { "am" } else { "pm" }.into(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn formats() {
        let at = |s: &str| s.parse::<jiff::civil::DateTime>().unwrap().to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
        let t = at("2026-03-02T00:05:09");
        for (pattern, want) in [
            ("YYYY-MM-DD", "2026-03-02"),
            ("dddd, MMMM Do YYYY", "Monday, March 2nd 2026"),
            ("YYYY/[Week] WW/ddd D.M.YY", "2026/Week 10/Mon 2.3.26"),
            ("HH:mm:ss h:mm A", "00:05:09 12:05 AM"),
            ("é [open", "é [open"),
        ] {
            assert_eq!(super::format(&t, pattern), want);
        }
        assert_eq!(super::format(&at("2026-03-11T13:00:00"), "Do h a"), "11th 1 pm");
    }
}
