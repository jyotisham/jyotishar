//! City timezone context + Python Hour formatting.
//! Port of temporal/time.py `Hour` / `Timezone` helpers used by
//! the day-details renderer and ICS writer.

use crate::festival::{date_add_days, date_diff_days, CivilDate};

// ---------------------------------------------------------------------------
// Timezone context + Python Hour formatting
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct TzCtx {
    pub tz_name: String,
    pub fixed_offset: Option<f64>,
}

impl TzCtx {
    pub fn new(tz_name: &str, fixed_offset: Option<f64>) -> Self {
        TzCtx {
            tz_name: tz_name.to_string(),
            fixed_offset,
        }
    }

    /// UTC offset (hours) in effect at the given JD (UTC-based).
    pub fn offset_at(&self, jd: f64) -> f64 {
        if let Some(v) = self.fixed_offset {
            return v;
        }
        use chrono::TimeZone;
        let Ok(tz) = self.tz_name.parse::<chrono_tz::Tz>() else {
            return 0.0;
        };
        let (y, m, d, frac_hour) = crate::time::jd_to_gregorian(jd);
        let naive = chrono::NaiveDate::from_ymd_opt(y as i32, m as u32, d as u32)
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .map(|ndt| ndt + chrono::Duration::seconds((frac_hour * 3600.0) as i64));
        let Some(naive) = naive else {
            return 0.0;
        };
        let local = tz.from_utc_datetime(&naive);
        (local.naive_local() - naive).num_seconds() as f64 / 3600.0
    }

    /// Local civil date + fractional hour-of-day for a JD.
    pub fn local_components(&self, jd: f64) -> ((i64, i64, i64), f64) {
        let local_jd = jd + self.offset_at(jd) / 24.0;
        let (y, m, d, hour) = crate::time::jd_to_gregorian(local_jd);
        ((y, m, d), hour)
    }

    /// Local datetime components (y, m, d, H, M, S, microsecond)
    /// for a JD, rounding the fractional second to the nearest
    /// microsecond like astropy's JD->datetime conversion.
    pub fn local_datetime(&self, jd: f64) -> (i64, i64, i64, i64, i64, i64, i64) {
        let ((y, m, d), hour) = self.local_components(jd);
        let total_us = (hour * 3_600_000_000.0).round() as i64;
        let (date, us_of_day) = if total_us >= 86_400_000_000 {
            (crate::festival::date_add_days((y, m, d), 1), total_us - 86_400_000_000)
        } else {
            ((y, m, d), total_us)
        };
        (
            date.0,
            date.1,
            date.2,
            us_of_day / 3_600_000_000,
            (us_of_day % 3_600_000_000) / 60_000_000,
            (us_of_day % 60_000_000) / 1_000_000,
            us_of_day % 1_000_000,
        )
    }

    /// UTC offset at jd formatted as Python datetime isoformat does
    /// (+HH:MM, or +HH:MM:SS when the offset has seconds).
    pub fn offset_iso(&self, jd: f64) -> String {
        let off_sec = (self.offset_at(jd) * 3600.0).round() as i64;
        let sign = if off_sec < 0 { '-' } else { '+' };
        let a = off_sec.abs();
        if a % 60 == 0 {
            format!("{}{:02}:{:02}", sign, a / 3600, (a % 3600) / 60)
        } else {
            format!("{}{:02}:{:02}:{:02}", sign, a / 3600, (a % 3600) / 60, a % 60)
        }
    }

    /// t1.isoformat() (aware-datetime form) as used in ICS UIDs.
    pub fn local_isoformat_aware(&self, jd: f64) -> String {
        let (y, m, d, hh, mm, ss, us) = self.local_datetime(jd);
        if us != 0 {
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:06}{}",
                y,
                m,
                d,
                hh,
                mm,
                ss,
                us,
                self.offset_iso(jd)
            )
        } else {
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}",
                y,
                m,
                d,
                hh,
                mm,
                ss,
                self.offset_iso(jd)
            )
        }
    }

    /// Python Hour.to_string() port ('hh:mm', 'hh:mm*', 'hh:mm!',
    /// 'hh:mm+' handling for the last-char suffix rules).
    pub fn hour_to_string_fmt(hours: f64, fmt: &str) -> String {
        // msec, secs = modf(hour*3600); msec = round(msec*1000)
        let total = hours * 3600.0;
        let mut secs = total.trunc();
        let frac = total - secs;
        let mut msec = (frac * 1000.0).round() as i64;
        if msec == 1000 {
            msec = 0;
            secs += 1.0;
        }
        let _ = msec;
        let mut hour = (secs / 3600.0).floor() as i64;
        secs %= 3600.0;
        let minute = (secs / 60.0).floor() as i64;
        let last = fmt.chars().last().unwrap_or('m');
        let mut suffix = "";
        if last == '*' || last == '!' {
            if hour >= 24 {
                suffix = if last == '*' { "*" } else { "!" };
            }
        } else if last == '+' {
            if hour >= 24 {
                hour -= 24;
                suffix = "(+1)";
            }
        } else if hour >= 24 {
            hour -= 24;
            suffix = "*";
        }
        format!("{:02}:{:02}{}", hour, minute, suffix)
    }

    /// Time.get_hour_str() (format 'hh:mm', no reference date).
    pub fn hhmm(&self, jd: f64) -> String {
        let (_, hour) = self.local_components(jd);
        Self::hour_to_string_fmt(hour, "hh:mm")
    }

    /// Time.get_hour_str(reference_date): shifts by whole days
    /// relative to the reference civil date first.
    pub fn hhmm_ref(&self, jd: f64, reference_date: CivilDate) -> String {
        let (local_date, hour) = self.local_components(jd);
        let diff = crate::festival::date_diff_days(local_date, reference_date);
        Self::hour_to_string_fmt(hour + 24.0 * diff as f64, "hh:mm")
    }

    /// strftime('%Y-%b-%d %H:%M') in local time (English month abbr).
    pub fn local_datetime_str(&self, jd: f64) -> String {
        let (y, m, d, hh, mm, _ss, _us) = self.local_datetime(jd);
        const MON: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        format!(
            "{:04}-{}-{:02} {:02}:{:02}",
            y,
            MON[(m.clamp(1, 12) - 1) as usize],
            d,
            hh,
            mm
        )
    }

    pub fn local_date_yyyymmdd(&self, jd: f64) -> String {
        let ((y, m, d), _) = self.local_components(jd);
        format!("{:04}{:02}{:02}", y, m, d)
    }

    pub fn local_date_iso(&self, jd: f64) -> String {
        let ((y, m, d), _) = self.local_components(jd);
        format!("{:04}-{:02}-{:02}", y, m, d)
    }

    /// ICS naive datetime "YYYYMMDDTHHMMSS".
    pub fn local_ics_datetime(&self, jd: f64) -> String {
        let (y, m, d, hh, mm, ss, _us) = self.local_datetime(jd);
        format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}",
            y, m, d, hh, mm, ss
        )
    }
}
