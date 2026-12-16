use crate::error::{DomainError, DomainResult};
use crate::ids::{CheckinId, EmployeeId, OperatorId, PunchId, ShiftId};
use crate::time::{BUSINESS_TZ, BusinessDate, UtcInstant};
use chrono::{Datelike, Timelike, Weekday};
use serde::{Deserialize, Serialize};

/// Minutes since midnight, 0..=1440.
pub type DayMinutes = i64;

/// Workdays mask: bit 0 = Monday .. bit 6 = Sunday.
pub const MON_FRI_MASK: u8 = 0b0001_1111;
pub const ALL_DAYS_MASK: u8 = 0b0111_1111;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Shift {
    pub id: ShiftId,
    pub name: String,
    pub start_minute: DayMinutes,
    pub end_minute: DayMinutes,
    pub grace_minutes: DayMinutes,
    pub workdays_mask: u8,
    pub created_at: UtcInstant,
}

impl Shift {
    pub fn new(
        name: impl Into<String>,
        start_minute: DayMinutes,
        end_minute: DayMinutes,
        grace_minutes: DayMinutes,
        workdays_mask: u8,
        now: UtcInstant,
    ) -> DomainResult<Self> {
        let name = name.into();
        if name.trim().len() < 2 {
            return Err(DomainError::validation(
                "E_SHIFT_NAME",
                "a shift needs a name of at least 2 characters",
            ));
        }
        for (label, value) in [("start", start_minute), ("end", end_minute)] {
            if !(0..=1_440).contains(&value) {
                return Err(DomainError::validation(
                    "E_SHIFT_TIME",
                    format!("shift {label} must be 0..=1440 minutes"),
                ));
            }
        }
        if end_minute <= start_minute {
            return Err(DomainError::validation(
                "E_SHIFT_TIME",
                "shift end must be after shift start (no overnight shifts in this edition)",
            ));
        }
        if !(0..=120).contains(&grace_minutes) {
            return Err(DomainError::validation(
                "E_SHIFT_GRACE",
                "grace must be 0..=120 minutes",
            ));
        }
        if workdays_mask == 0 || workdays_mask > ALL_DAYS_MASK {
            return Err(DomainError::validation(
                "E_SHIFT_DAYS",
                "a shift needs at least one workday",
            ));
        }
        Ok(Self {
            id: ShiftId::new(),
            name: name.trim().to_owned(),
            start_minute,
            end_minute,
            grace_minutes,
            workdays_mask,
            created_at: now,
        })
    }

    pub fn is_workday(&self, date: BusinessDate) -> bool {
        let weekday = date.naive().weekday();
        let bit = match weekday {
            Weekday::Mon => 0,
            Weekday::Tue => 1,
            Weekday::Wed => 2,
            Weekday::Thu => 3,
            Weekday::Fri => 4,
            Weekday::Sat => 5,
            Weekday::Sun => 6,
        };
        (self.workdays_mask >> bit) & 1 == 1
    }

    pub fn late_minutes(&self, in_minute: DayMinutes) -> DayMinutes {
        (in_minute - (self.start_minute + self.grace_minutes)).max(0)
    }

    pub fn overtime_minutes(&self, out_minute: DayMinutes) -> DayMinutes {
        (out_minute - (self.end_minute + self.grace_minutes)).max(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckinSource {
    Manual,
    Import,
    /// Materialized from HR-approved employee-portal punches.
    Portal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Checkin {
    pub id: CheckinId,
    pub employee_id: EmployeeId,
    pub date: BusinessDate,
    pub in_minute: DayMinutes,
    pub out_minute: DayMinutes,
    pub source: CheckinSource,
    pub note: Option<String>,
    pub created_at: UtcInstant,
}

impl Checkin {
    pub fn record(
        employee_id: EmployeeId,
        date: BusinessDate,
        in_minute: DayMinutes,
        out_minute: DayMinutes,
        source: CheckinSource,
        note: Option<String>,
        now: UtcInstant,
    ) -> DomainResult<Self> {
        for (label, value) in [("in", in_minute), ("out", out_minute)] {
            if !(0..=1_440).contains(&value) {
                return Err(DomainError::validation(
                    "E_CHECKIN_TIME",
                    format!("check-in {label} must be 0..=1440 minutes"),
                ));
            }
        }
        if out_minute <= in_minute {
            return Err(DomainError::validation(
                "E_CHECKIN_TIME",
                "check-out must be after check-in on the same day",
            ));
        }
        if let Some(note) = note.as_deref()
            && note.len() > 500
        {
            return Err(DomainError::validation(
                "E_CHECKIN_NOTE",
                "a check-in note is at most 500 characters",
            ));
        }
        Ok(Self {
            id: CheckinId::new(),
            employee_id,
            date,
            in_minute,
            out_minute,
            source,
            note,
            created_at: now,
        })
    }

    pub fn worked_minutes(&self) -> DayMinutes {
        self.out_minute - self.in_minute
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AttendanceDay {
    pub date: BusinessDate,
    pub present: bool,
    pub late_minutes: DayMinutes,
    pub overtime_minutes: DayMinutes,
    pub worked_minutes: DayMinutes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AttendanceSummary {
    pub employee_id: EmployeeId,
    pub year: i32,
    pub month: u32,
    pub workdays: u32,
    pub present_days: u32,
    pub absent_days: u32,
    pub late_minutes: DayMinutes,
    pub overtime_minutes: DayMinutes,
    pub worked_minutes: DayMinutes,
}

/// Deterministic monthly summary. `checkins` may contain duplicates for one
/// date; the earliest in and latest out win. Dates outside the month are
/// ignored. Absent days are workdays without a check-in; leave and holidays
/// are subtracted by the caller, which owns that data.
pub fn summarize_month(
    employee_id: EmployeeId,
    year: i32,
    month: u32,
    shift: &Shift,
    checkins: &[Checkin],
    workdays_in_month: u32,
) -> AttendanceSummary {
    use std::collections::BTreeMap;
    let mut per_day: BTreeMap<BusinessDate, (DayMinutes, DayMinutes)> = BTreeMap::new();
    for checkin in checkins {
        if checkin.employee_id != employee_id {
            continue;
        }
        if checkin.date.year() != year || checkin.date.month() != month {
            continue;
        }
        per_day
            .entry(checkin.date)
            .and_modify(|slot| {
                slot.0 = slot.0.min(checkin.in_minute);
                slot.1 = slot.1.max(checkin.out_minute);
            })
            .or_insert((checkin.in_minute, checkin.out_minute));
    }
    let mut present_days = 0_u32;
    let mut late_minutes = 0_i64;
    let mut overtime_minutes = 0_i64;
    let mut worked_minutes = 0_i64;
    for (in_min, out_min) in per_day.values() {
        present_days += 1;
        late_minutes += shift.late_minutes(*in_min);
        overtime_minutes += shift.overtime_minutes(*out_min);
        worked_minutes += out_min - in_min;
    }
    let absent_days = workdays_in_month.saturating_sub(present_days);
    AttendanceSummary {
        employee_id,
        year,
        month,
        workdays: workdays_in_month,
        present_days,
        absent_days,
        late_minutes,
        overtime_minutes,
        worked_minutes,
    }
}

/// One office/worksite geofence an employee punch must fall inside.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GeofenceLocation {
    pub id: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub radius_m: u32,
}

impl GeofenceLocation {
    pub fn validate(&self) -> DomainResult<()> {
        if self.id.trim().is_empty() {
            return Err(DomainError::validation(
                "E_GEOFENCE",
                "a geofence location needs an id",
            ));
        }
        if self.name.trim().len() < 2 {
            return Err(DomainError::validation(
                "E_GEOFENCE",
                "a geofence location needs a name of at least 2 characters",
            ));
        }
        if !(-90.0..=90.0).contains(&self.latitude) || !(-180.0..=180.0).contains(&self.longitude) {
            return Err(DomainError::validation(
                "E_GEOFENCE",
                "latitude must be -90..=90 and longitude -180..=180",
            ));
        }
        if !(10..=10_000).contains(&self.radius_m) {
            return Err(DomainError::validation(
                "E_GEOFENCE",
                "geofence radius must be between 10 and 10000 metres",
            ));
        }
        Ok(())
    }
}

/// Operator-maintained attendance-portal settings (settings key
/// `attendance.portal`): whether the embedded employee portal listens,
/// its TCP port, and the geofence locations punches must fall inside.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AttendancePortalConfig {
    pub enabled: bool,
    pub port: u16,
    pub locations: Vec<GeofenceLocation>,
}

impl Default for AttendancePortalConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 17_890,
            locations: Vec::new(),
        }
    }
}

/// Punches reporting a worse (larger) GPS accuracy radius are refused: a
/// coarse network fix cannot prove presence inside a small office geofence.
pub const PORTAL_MAX_ACCURACY_M: f64 = 500.0;

impl AttendancePortalConfig {
    pub fn validate(&self) -> DomainResult<()> {
        if self.port < 1024 {
            return Err(DomainError::validation(
                "E_PORTAL_PORT",
                "the portal port must be between 1024 and 65535",
            ));
        }
        if self.enabled && self.locations.is_empty() {
            return Err(DomainError::validation(
                "E_PORTAL_GEOFENCE",
                "add at least one office location before enabling the attendance portal",
            ));
        }
        let mut names = std::collections::BTreeSet::new();
        let mut ids = std::collections::BTreeSet::new();
        for location in &self.locations {
            location.validate()?;
            if !names.insert(location.name.trim().to_lowercase()) {
                return Err(DomainError::validation(
                    "E_GEOFENCE",
                    "geofence location names must be unique",
                ));
            }
            if !ids.insert(location.id.trim().to_owned()) {
                return Err(DomainError::validation(
                    "E_GEOFENCE",
                    "geofence location ids must be unique",
                ));
            }
        }
        Ok(())
    }
}

/// Great-circle distance in metres (haversine, mean Earth radius).
pub fn haversine_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const EARTH_RADIUS_M: f64 = 6_371_000.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * a.sqrt().clamp(0.0, 1.0).asin()
}

/// Nearest configured geofence location and its distance in metres.
pub fn nearest_geofence(
    locations: &[GeofenceLocation],
    latitude: f64,
    longitude: f64,
) -> Option<(&GeofenceLocation, f64)> {
    locations
        .iter()
        .map(|location| {
            (
                location,
                haversine_meters(latitude, longitude, location.latitude, location.longitude),
            )
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Jakarta-local minute of day (0..=1439) for a UTC instant.
pub fn business_minute_of_day(instant: UtcInstant) -> DayMinutes {
    let local = instant.datetime().with_timezone(&BUSINESS_TZ);
    i64::from(local.hour()) * 60 + i64::from(local.minute())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PunchKind {
    In,
    Out,
}

impl PunchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "in" | "check_in" | "checkin" => Some(Self::In),
            "out" | "check_out" | "checkout" => Some(Self::Out),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PunchStatus {
    Pending,
    Approved,
    Rejected,
}

impl PunchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "approved" => Some(Self::Approved),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// One employee check-in / check-out punch captured by the attendance
/// portal inside a geofence. Pending until a named HR operator approves
/// or rejects it; approving both an In and an Out for the same business
/// date materializes the day's check-in record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PortalPunch {
    pub id: PunchId,
    pub employee_id: EmployeeId,
    pub work_date: BusinessDate,
    pub kind: PunchKind,
    pub at: UtcInstant,
    /// Jakarta-local minute of day (0..=1439) derived from `at`.
    pub minute: DayMinutes,
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_m: Option<f64>,
    pub distance_m: f64,
    pub location_id: String,
    pub location_name: String,
    pub radius_m: u32,
    pub status: PunchStatus,
    pub review_note: Option<String>,
    pub reviewed_by: Option<OperatorId>,
    pub reviewed_at: Option<UtcInstant>,
    pub created_at: UtcInstant,
}

impl PortalPunch {
    pub fn inside_geofence(&self) -> bool {
        self.distance_m <= f64::from(self.radius_m)
    }
}

/// Employee-portal login credential: the employee number + a PIN whose
/// Argon2 hash lives in the database. Lockout mirrors the operator vault:
/// repeated failures lock the credential until a timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EmployeePortalCredential {
    pub employee_id: EmployeeId,
    pub pin_hash: String,
    pub active: bool,
    pub failed_attempts: i64,
    pub locked_until: Option<UtcInstant>,
    pub last_login_at: Option<UtcInstant>,
    pub created_at: UtcInstant,
}

impl EmployeePortalCredential {
    pub const MAX_FAILED_ATTEMPTS: i64 = 5;
    pub const LOCKOUT_MINUTES: i64 = 15;

    pub fn is_locked(&self, now: UtcInstant) -> bool {
        self.locked_until.is_some_and(|until| until > now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::UtcInstant;

    fn now() -> UtcInstant {
        UtcInstant::from_millis(1_700_000_000_000).unwrap()
    }

    #[test]
    fn shift_rejects_bad_times() {
        assert!(Shift::new("Pagi", 480, 480, 10, MON_FRI_MASK, now()).is_err());
        assert!(Shift::new("Pagi", 1020, 480, 10, MON_FRI_MASK, now()).is_err());
        assert!(Shift::new("P", 480, 1020, 10, MON_FRI_MASK, now()).is_err());
        assert!(Shift::new("Pagi", 480, 1020, 200, MON_FRI_MASK, now()).is_err());
        assert!(Shift::new("Pagi", 480, 1020, 10, 0, now()).is_err());
    }

    #[test]
    fn checkin_rejects_out_before_in() {
        let emp = EmployeeId::new();
        let date = BusinessDate::parse("2026-02-02").unwrap();
        assert!(
            Checkin::record(emp, date, 1_020, 480, CheckinSource::Manual, None, now()).is_err()
        );
        assert!(Checkin::record(emp, date, -1, 480, CheckinSource::Manual, None, now()).is_err());
    }

    #[test]
    fn late_and_overtime_use_grace() {
        let shift = Shift::new("Pagi", 480, 1_020, 10, MON_FRI_MASK, now()).unwrap();
        assert_eq!(shift.late_minutes(485), 0);
        assert_eq!(shift.late_minutes(500), 10);
        assert_eq!(shift.overtime_minutes(1_025), 0);
        assert_eq!(shift.overtime_minutes(1_060), 30);
    }

    #[test]
    fn summary_counts_present_and_absent() {
        let emp = EmployeeId::new();
        let shift = Shift::new("Pagi", 480, 1_020, 10, MON_FRI_MASK, now()).unwrap();
        let d1 = BusinessDate::parse("2026-02-02").unwrap();
        let d2 = BusinessDate::parse("2026-02-03").unwrap();
        let c1 = Checkin::record(emp, d1, 485, 1_060, CheckinSource::Manual, None, now()).unwrap();
        let c2 = Checkin::record(emp, d2, 480, 1_020, CheckinSource::Manual, None, now()).unwrap();
        let summary = summarize_month(emp, 2026, 2, &shift, &[c1, c2], 20);
        assert_eq!(summary.present_days, 2);
        assert_eq!(summary.absent_days, 18);
        assert_eq!(summary.overtime_minutes, 30);
    }

    #[test]
    fn haversine_monas_and_geofence_edges() {
        // Monas (Jakarta) to Bundaran HI is roughly 2.0 km.
        let distance = haversine_meters(-6.175_392, 106.827_153, -6.193_093, 106.822_900);
        assert!(
            (1_800.0..=2_300.0).contains(&distance),
            "distance {distance}"
        );
        assert!(haversine_meters(-6.2, 106.8, -6.2, 106.8) < 1e-6);
        let location = GeofenceLocation {
            id: "loc-1".into(),
            name: "Kantor Pusat".into(),
            latitude: -6.175_392,
            longitude: 106.827_153,
            radius_m: 100,
        };
        assert!(location.validate().is_ok());
        let (nearest, metres) =
            nearest_geofence(std::slice::from_ref(&location), -6.175_5, 106.827_2).unwrap();
        assert_eq!(nearest.name, "Kantor Pusat");
        assert!(metres < 100.0);
        let bad = GeofenceLocation {
            radius_m: 5,
            ..location.clone()
        };
        assert!(bad.validate().is_err());
        let portal = AttendancePortalConfig {
            enabled: true,
            port: 17890,
            locations: vec![location],
        };
        assert!(portal.validate().is_ok());
        let duplicate = AttendancePortalConfig {
            locations: vec![portal.locations[0].clone(), portal.locations[0].clone()],
            ..portal.clone()
        };
        assert!(duplicate.validate().is_err());
        let low_port = AttendancePortalConfig {
            port: 80,
            ..portal.clone()
        };
        assert!(low_port.validate().is_err());
        let empty_enabled = AttendancePortalConfig {
            enabled: true,
            port: 17890,
            locations: Vec::new(),
        };
        assert!(empty_enabled.validate().is_err());
        let duplicate_id = GeofenceLocation {
            id: portal.locations[0].id.clone(),
            name: "Cabang".into(),
            ..portal.locations[0].clone()
        };
        let duplicate_ids = AttendancePortalConfig {
            locations: vec![portal.locations[0].clone(), duplicate_id],
            ..portal
        };
        assert!(duplicate_ids.validate().is_err());
    }

    #[test]
    fn business_minute_of_day_is_jakarta_local() {
        // 2026-12-15T01:30:00Z is 08:30 WIB.
        let instant = crate::time::UtcInstant::from_rfc3339("2026-12-15T01:30:00Z").unwrap();
        assert_eq!(business_minute_of_day(instant), 510);
        // 2026-12-15T18:10:00Z is 01:10 WIB next day.
        let evening = crate::time::UtcInstant::from_rfc3339("2026-12-15T18:10:00Z").unwrap();
        assert_eq!(business_minute_of_day(evening), 70);
        assert_eq!(evening.business_date().to_string(), "2026-12-16");
    }

    #[test]
    fn summary_ignores_other_employee_and_month() {
        let emp = EmployeeId::new();
        let other = EmployeeId::new();
        let shift = Shift::new("Pagi", 480, 1_020, 10, MON_FRI_MASK, now()).unwrap();
        let d1 = BusinessDate::parse("2026-02-02").unwrap();
        let d2 = BusinessDate::parse("2026-03-02").unwrap();
        let c1 =
            Checkin::record(other, d1, 480, 1_020, CheckinSource::Manual, None, now()).unwrap();
        let c2 = Checkin::record(emp, d2, 480, 1_020, CheckinSource::Manual, None, now()).unwrap();
        let summary = summarize_month(emp, 2026, 2, &shift, &[c1, c2], 20);
        assert_eq!(summary.present_days, 0);
        assert_eq!(summary.absent_days, 20);
    }
}
