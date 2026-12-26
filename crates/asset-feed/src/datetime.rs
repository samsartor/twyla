//! Validation and RFC 3339 / RFC 2822 formatting for Typst [`Datetime`] values.

use ecow::{EcoString, EcoVec, eco_format, eco_vec};
use typst_library::diag::{SourceDiagnostic, SourceResult};
use typst_library::foundations::Datetime;
use typst_syntax::Span;

const MAX_TIMEZONE_OFFSET_MINUTES: i32 = 23 * 60 + 59; // 1439

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A validated Typst [`Datetime`] guaranteed to contain a full calendar date
/// (`0000..=9999`), with missing time components defaulted to `00:00:00`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ValidatedDatetime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// ISO weekday: 1 = Monday .. 7 = Sunday.
    weekday: u8,
}

impl Ord for ValidatedDatetime {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
        )
            .cmp(&(
                other.year,
                other.month,
                other.day,
                other.hour,
                other.minute,
                other.second,
            ))
    }
}

impl PartialOrd for ValidatedDatetime {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Validate `timezone_offset_minutes` is within `-1439..=1439` (`-23:59..=+23:59`).
pub(crate) fn validate_timezone_offset(offset_minutes: i32, span: Span) -> SourceResult<()> {
    if !(-MAX_TIMEZONE_OFFSET_MINUTES..=MAX_TIMEZONE_OFFSET_MINUTES).contains(&offset_minutes) {
        return Err(err(
            span,
            eco_format!(
                "feed `timezone` offset ({offset_minutes} minutes) must be between -1439 and 1439"
            ),
        ));
    }
    Ok(())
}

/// Validate a Typst [`Datetime`] for use in an Atom or RSS feed.
///
/// Requires `year`, `month`, and `day` (rejects time-only datetimes), validates
/// that `year` fits in 4 digits (`0..=9999`), and defaults missing time fields
/// to `00:00:00`.
pub(crate) fn validate_datetime(
    dt: Datetime,
    context: &str,
    span: Span,
) -> SourceResult<ValidatedDatetime> {
    let (Some(year), Some(month), Some(day)) = (dt.year(), dt.month(), dt.day()) else {
        return Err(err(
            span,
            eco_format!("{context}: datetime must include a date (year, month, and day)"),
        ));
    };

    if !(0..=9999).contains(&year) {
        return Err(err(
            span,
            eco_format!("{context}: datetime year {year} must be between 0 and 9999"),
        ));
    }

    let hour = dt.hour().unwrap_or(0);
    let minute = dt.minute().unwrap_or(0);
    let second = dt.second().unwrap_or(0);
    let weekday = dt
        .weekday()
        .unwrap_or_else(|| iso_weekday(year, month, day));

    Ok(ValidatedDatetime {
        year,
        month,
        day,
        hour,
        minute,
        second,
        weekday,
    })
}

impl ValidatedDatetime {
    /// Format as RFC 3339 (Atom 1.0), e.g. `2026-04-12T00:00:00Z` or
    /// `2026-04-12T09:30:00-05:00`.
    pub(crate) fn format_rfc3339(self, offset_minutes: i32) -> EcoString {
        let mut out = eco_format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
        );
        if offset_minutes == 0 {
            out.push('Z');
        } else {
            let sign = if offset_minutes < 0 { '-' } else { '+' };
            let abs = offset_minutes.unsigned_abs();
            let hh = abs / 60;
            let mm = abs % 60;
            out.push_str(&eco_format!("{sign}{hh:02}:{mm:02}"));
        }
        out
    }

    /// Format as RFC 2822 (RSS 2.0), e.g. `Sun, 12 Apr 2026 00:00:00 +0000` or
    /// `Sun, 12 Apr 2026 09:30:00 -0500`.
    pub(crate) fn format_rfc2822(self, offset_minutes: i32) -> EcoString {
        let wd = WEEKDAYS[usize::from(self.weekday.saturating_sub(1).min(6))];
        let mon = MONTHS[usize::from(self.month.saturating_sub(1).min(11))];
        let (sign, hh, mm) = if offset_minutes < 0 {
            let abs = offset_minutes.unsigned_abs();
            ('-', abs / 60, abs % 60)
        } else {
            let abs = offset_minutes.unsigned_abs();
            ('+', abs / 60, abs % 60)
        };
        eco_format!(
            "{wd}, {:02} {mon} {:04} {:02}:{:02}:{:02} {sign}{hh:02}{mm:02}",
            self.day,
            self.year,
            self.hour,
            self.minute,
            self.second,
        )
    }
}

/// Fallback ISO weekday computation (1 = Monday .. 7 = Sunday) using Howard
/// Hinnant's civil-from-days algorithm, in case `Datetime::weekday()` returns
/// `None`.
pub(crate) fn iso_weekday(year: i32, month: u8, day: u8) -> u8 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    let days_since_epoch = era * 146_097 + doe - 719_468; // 1970-01-01 = 0 (Thursday = 4)
    // Shift so Monday = 0 .. Sunday = 6, then add 1.
    ((days_since_epoch + 3).rem_euclid(7) + 1) as u8
}

fn err(span: Span, msg: EcoString) -> EcoVec<SourceDiagnostic> {
    eco_vec![SourceDiagnostic::error(span, msg)]
}
