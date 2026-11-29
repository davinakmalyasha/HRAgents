//! Company work calendar: week mask plus operator-maintained public holidays.
//!
//! Payroll, attendance, and leave all need the same answer to "is this a
//! working day?". Keeping that rule here prevents the three domains drifting
//! apart and makes proration reproducible from a calendar snapshot.

use crate::time::BusinessDate;
use chrono::Datelike;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Monday through Friday.
pub const MON_FRI_MASK: u8 = 0b0001_1111;
/// Monday through Saturday.
pub const MON_SAT_MASK: u8 = 0b0011_1111;
/// Every day.
pub const ALL_DAYS_MASK: u8 = 0b0111_1111;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PublicHoliday {
    pub date: BusinessDate,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkCalendar {
    workweek_mask: u8,
    holidays: BTreeSet<BusinessDate>,
}

impl Default for WorkCalendar {
    fn default() -> Self {
        Self::monday_to_friday()
    }
}

impl WorkCalendar {
    pub fn new(workweek_mask: u8, holidays: impl IntoIterator<Item = BusinessDate>) -> Self {
        Self {
            workweek_mask: workweek_mask & ALL_DAYS_MASK,
            holidays: holidays.into_iter().collect(),
        }
    }

    pub fn monday_to_friday() -> Self {
        Self::new(MON_FRI_MASK, [])
    }

    pub fn workweek_mask(&self) -> u8 {
        self.workweek_mask
    }

    pub fn holidays(&self) -> &BTreeSet<BusinessDate> {
        &self.holidays
    }

    pub fn is_workday(&self, date: BusinessDate) -> bool {
        let day = date.naive().weekday().num_days_from_monday();
        self.workweek_mask & (1_u8 << day) != 0 && !self.holidays.contains(&date)
    }

    /// Inclusive count of working days in `[start, end]`.
    pub fn working_days_between(&self, start: BusinessDate, end: BusinessDate) -> u32 {
        if end < start {
            return 0;
        }
        let mut date = start;
        let mut count = 0_u32;
        while date <= end {
            if self.is_workday(date) {
                count += 1;
            }
            date = date.add_days(1);
        }
        count
    }

    /// Working days in the calendar month containing `period`.
    pub fn working_days_in_month(&self, period: BusinessDate) -> u32 {
        let first = BusinessDate::parse(&format!("{:04}-{:02}-01", period.year(), period.month()))
            .expect("valid month");
        let mut date = first;
        let mut count = 0_u32;
        while date.year() == period.year() && date.month() == period.month() {
            if self.is_workday(date) {
                count += 1;
            }
            date = date.add_days(1);
        }
        count
    }

    /// Leave duration in half-days (`x2`) for a date range. `days_x2` is
    /// authoritative for balances, but payroll needs the workday overlap so a
    /// weekend inside a leave request cannot be paid as an absent workday.
    pub fn leave_workdays_x2(
        &self,
        start: BusinessDate,
        end: BusinessDate,
        half_day_start: bool,
        half_day_end: bool,
    ) -> i32 {
        if end < start {
            return 0;
        }
        let workdays = self.working_days_between(start, end) as i32;
        if workdays == 0 {
            return 0;
        }
        if start == end {
            return if half_day_start || half_day_end { 1 } else { 2 };
        }
        let mut x2 = workdays * 2;
        if half_day_start && self.is_workday(start) {
            x2 -= 1;
        }
        if half_day_end && self.is_workday(end) {
            x2 -= 1;
        }
        x2.max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> BusinessDate {
        BusinessDate::parse(value).unwrap()
    }

    #[test]
    fn weekends_and_holidays_are_not_workdays() {
        let calendar = WorkCalendar::new(MON_FRI_MASK, [date("2026-11-26")]);
        assert!(calendar.is_workday(date("2026-11-25")));
        assert!(!calendar.is_workday(date("2026-11-26")));
        assert!(!calendar.is_workday(date("2026-11-28")));
    }

    #[test]
    fn six_day_week_counts_saturday() {
        let calendar = WorkCalendar::new(MON_SAT_MASK, []);
        assert!(calendar.is_workday(date("2026-11-28")));
        assert!(!calendar.is_workday(date("2026-11-29")));
    }

    #[test]
    fn working_days_in_month_matches_the_calendar() {
        let calendar = WorkCalendar::new(MON_FRI_MASK, [date("2026-11-26")]);
        // November 2026 has 21 Monday-Friday days; one public holiday leaves 20.
        assert_eq!(calendar.working_days_in_month(date("2026-11-01")), 20);
    }

    #[test]
    fn leave_half_days_cross_weekends_without_counting_them() {
        let calendar = WorkCalendar::monday_to_friday();
        // Friday 2026-11-27 through Monday 2026-11-30 = two workdays.
        assert_eq!(
            calendar.leave_workdays_x2(date("2026-11-27"), date("2026-11-30"), false, false),
            4
        );
        // A half-day on the Monday subtracts one half-day.
        assert_eq!(
            calendar.leave_workdays_x2(date("2026-11-27"), date("2026-11-30"), false, true),
            3
        );
    }

    #[test]
    fn single_day_half_leave_is_one_half_day() {
        let calendar = WorkCalendar::monday_to_friday();
        assert_eq!(
            calendar.leave_workdays_x2(date("2026-11-25"), date("2026-11-25"), true, false),
            1
        );
        assert_eq!(
            calendar.leave_workdays_x2(date("2026-11-25"), date("2026-11-25"), false, false),
            2
        );
    }

    #[test]
    fn calendar_excludes_holidays_from_a_leave_span() {
        let calendar = WorkCalendar::new(MON_FRI_MASK, [date("2026-11-26")]);
        assert_eq!(
            calendar.leave_workdays_x2(date("2026-11-25"), date("2026-11-27"), false, false),
            4
        );
    }
}
