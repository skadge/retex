//! Dates: ISO 8601 with the EDTF extensions biblatex supports (ranges,
//! open ranges, uncertain and approximate dates, unspecified digits,
//! seasons, times and zones), and the legacy `year` and `month` fields.

/// One end of a date.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DatePart {
    pub year: Option<i64>,
    pub month: Option<u32>,
    pub day: Option<u32>,
    pub hour: Option<u32>,
    pub minute: Option<u32>,
    pub second: Option<u32>,
    pub timezone: Option<String>,
    pub season: Option<String>,
    pub circa: bool,
    pub uncertain: bool,
}

/// A parsed date field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Date {
    pub start: DatePart,
    /// The end of a range (an open end has no year).
    pub end: Option<DatePart>,
    /// A range open at its start (`../2020`): no start year.
    pub open_start: bool,
    /// `1034/`: the end is unknown (`/..` is open, not unknown).
    pub end_unknown: bool,
    /// `/1034`: the start is unknown.
    pub start_unknown: bool,
    /// What unspecified digits stand for (`yearindecade`...).
    pub unspecified: Option<String>,
}

fn season(n: u32) -> Option<&'static str> {
    Some(match n {
        21 => "spring",
        22 => "summer",
        23 => "autumn",
        24 => "winter",
        25 => "springN",
        26 => "summerN",
        27 => "autumnN",
        28 => "winterN",
        29 => "springS",
        30 => "summerS",
        31 => "autumnS",
        32 => "winterS",
        33 => "Q1",
        34 => "Q2",
        35 => "Q3",
        36 => "Q4",
        37 => "QD1",
        38 => "QD2",
        39 => "QD3",
        40 => "S1",
        41 => "S2",
        _ => return None,
    })
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Parses one end of a date (without range syntax).
fn parse_part(s: &str) -> Option<DatePart> {
    let mut p = DatePart::default();
    let mut s = s.trim();
    // Qualifiers at the end.
    loop {
        if let Some(r) = s.strip_suffix('?') {
            p.uncertain = true;
            s = r;
        } else if let Some(r) = s.strip_suffix('~') {
            p.circa = true;
            s = r;
        } else if let Some(r) = s.strip_suffix('%') {
            p.circa = true;
            p.uncertain = true;
            s = r;
        } else {
            break;
        }
    }
    let (date, time) = match s.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let (neg, date) = match date.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, date),
    };
    let fields: Vec<&str> = date.split('-').collect();
    let digits = |x: &str, n: usize| x.len() == n && x.chars().all(|c| c.is_ascii_digit());
    if fields.is_empty() || !digits(fields[0], 4) {
        return None;
    }
    let y: i64 = fields[0].parse().ok()?;
    p.year = Some(if neg { -y } else { y });
    if let Some(m) = fields.get(1) {
        if !digits(m, 2) {
            return None;
        }
        let m: u32 = m.parse().ok()?;
        if (21..=41).contains(&m) && fields.len() == 2 {
            p.season = Some(season(m)?.to_owned());
        } else if (1..=12).contains(&m) {
            p.month = Some(m);
        } else {
            return None;
        }
    }
    if let Some(d) = fields.get(2) {
        if !digits(d, 2) {
            return None;
        }
        let d: u32 = d.parse().ok()?;
        let m = p.month?;
        if d == 0 || d > days_in_month(p.year?, m) {
            return None;
        }
        p.day = Some(d);
    }
    if fields.len() > 3 {
        return None;
    }
    if let Some(t) = time {
        p.day?;
        let (t, tz) = if let Some(r) = t.strip_suffix('Z') {
            (r, Some("Z".to_owned()))
        } else if let Some(i) = t.rfind(['+', '-']) {
            let z = &t[i..];
            let tz = match z.split_once(':') {
                Some((h, m)) => format!("{h}\\bibtzminsep {m}"),
                None => z.to_owned(),
            };
            (&t[..i], Some(tz))
        } else {
            (t, None)
        };
        let parts: Vec<&str> = t.split(':').collect();
        if parts.len() != 3 || !parts.iter().all(|x| digits(x, 2)) {
            return None;
        }
        p.hour = Some(parts[0].parse().ok()?);
        p.minute = Some(parts[1].parse().ok()?);
        if let Some(sec) = parts.get(2) {
            p.second = Some(sec.parse().ok()?);
        }
        p.timezone = tz;
    }
    Some(p)
}

/// Parses a date field (`None` for an invalid format).
pub(crate) fn parse(s: &str) -> Option<Date> {
    let s = s.trim();
    // Unspecified digits.
    if s.contains('X') {
        return parse_unspecified(s);
    }
    if let Some((a, b)) = s.split_once('/') {
        let mut d = Date::default();
        if a.is_empty() || a == ".." {
            d.open_start = true;
            d.start_unknown = a.is_empty();
        } else {
            d.start = parse_part(a)?;
        }
        if b.is_empty() || b == ".." {
            d.end = Some(DatePart::default());
            d.end_unknown = b.is_empty();
        } else {
            d.end = Some(parse_part(b)?);
        }
        return Some(d);
    }
    Some(Date {
        start: parse_part(s)?,
        ..Default::default()
    })
}

fn parse_unspecified(s: &str) -> Option<Date> {
    let (lo, hi, what) = match s.len() {
        4 if s.ends_with("XX") && !s[..2].contains('X') => (
            format!("{}00", &s[..2]),
            format!("{}99", &s[..2]),
            "yearincentury",
        ),
        4 if s.ends_with('X') && !s[..3].contains('X') => (
            format!("{}0", &s[..3]),
            format!("{}9", &s[..3]),
            "yearindecade",
        ),
        7 if s.ends_with("-XX") => (
            format!("{}-01", &s[..4]),
            format!("{}-12", &s[..4]),
            "monthinyear",
        ),
        10 if s.ends_with("-XX") && !s[..7].contains('X') => {
            let y: i64 = s[..4].parse().ok()?;
            let m: u32 = s[5..7].parse().ok()?;
            (
                format!("{}-01", &s[..7]),
                format!("{}-{:02}", &s[..7], days_in_month(y, m)),
                "dayinmonth",
            )
        }
        10 if s.ends_with("-XX-XX") => (
            format!("{}-01-01", &s[..4]),
            format!("{}-12-31", &s[..4]),
            "dayinyear",
        ),
        _ => return None,
    };
    Some(Date {
        start: parse_part(&lo)?,
        end: Some(parse_part(&hi)?),
        unspecified: Some(what.to_owned()),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_and_edtf() {
        let d = parse("2020-05-17/2021-01-02").unwrap();
        assert_eq!(d.start.day, Some(17));
        assert_eq!(d.end.unwrap().year, Some(2021));
        assert!(parse("2020-13-45").is_none());
        assert!(parse("May 2020").is_none());
        assert_eq!(
            parse("2020-22").unwrap().start.season.as_deref(),
            Some("summer")
        );
        let d = parse("19XX").unwrap();
        assert_eq!(d.start.year, Some(1900));
        assert_eq!(d.end.unwrap().year, Some(1999));
        assert!(parse("2020-05-17T10:20/2020-05-17T11:30").is_none());
    }
}
