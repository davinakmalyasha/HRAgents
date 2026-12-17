//! Attendance, reports, org chart, hiring-flow completion, and share-out
//! helpers (mailto links and calendar files). No network, no SMTP: the human
//! sends through their own mail app; the app only prepares exact text.

use super::{AppError, AppResult, AppService, AttendanceCsvOutcome};
use hragents_core::attendance::{self, CheckinSource, Shift};
use hragents_core::error::DomainError;
use hragents_core::hiring::{ApplicationStage, JobStatus};
use hragents_core::ids::{ApplicationId, EmployeeId, JobId, MessageId, ShiftId};
use hragents_core::reports::{self, CompanyReport, HiringFunnelRow, LeaveRecapRow, PayrollCostRow};
use hragents_core::time::{BusinessDate, UtcInstant};

/// File-path attendance import bounds (the string path keeps its
/// smaller 10 MB / 50k-row limits via `check_csv_bounds`).
const MAX_ATTENDANCE_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ATTENDANCE_FILE_ROWS: usize = 1_000_000;
const ATTENDANCE_IMPORT_CHUNK: usize = 2_000;
const ATTENDANCE_ERROR_CAP: usize = 200;

/// Pass-1 result of a phased attendance file import.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AttendanceImportBeginView {
    pub file_sha256: String,
    pub rows_total: usize,
    pub errors: Vec<String>,
}

/// One committed chunk of a phased attendance file import.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AttendanceImportChunkView {
    pub inserted: usize,
    pub skipped: usize,
    pub next_offset: usize,
    pub done: bool,
}

fn parse_minutes(value: &str) -> Option<i64> {
    let (hours, minutes) = value.split_once(':')?;
    let hours: i64 = hours.trim().parse().ok()?;
    let minutes: i64 = minutes.trim().parse().ok()?;
    if !(0..=23).contains(&hours) || !(0..=59).contains(&minutes) {
        return None;
    }
    Some(hours * 60 + minutes)
}

pub(crate) fn stage_from_str(raw: &str) -> AppResult<ApplicationStage> {
    match raw {
        "imported" => Ok(ApplicationStage::Imported),
        "screening" => Ok(ApplicationStage::Screening),
        "review" => Ok(ApplicationStage::Review),
        "interview" => Ok(ApplicationStage::Interview),
        "offer" => Ok(ApplicationStage::Offer),
        "hired" => Ok(ApplicationStage::Hired),
        "rejected" => Ok(ApplicationStage::Rejected),
        "withdrawn" => Ok(ApplicationStage::Withdrawn),
        _ => Err(AppError::Domain(
            hragents_core::error::DomainError::validation(
                "E_STAGE",
                "unknown application stage; use imported/screening/review/interview/offer/hired/rejected/withdrawn",
            ),
        )),
    }
}

fn job_status_from_str(raw: &str) -> AppResult<JobStatus> {
    match raw {
        "draft" => Ok(JobStatus::Draft),
        "open" => Ok(JobStatus::Open),
        "paused" => Ok(JobStatus::Paused),
        "closed" => Ok(JobStatus::Closed),
        _ => Err(AppError::Domain(
            hragents_core::error::DomainError::validation(
                "E_JOB_STATUS",
                "unknown job status; use draft/open/paused/closed",
            ),
        )),
    }
}

fn ics_escape(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\r', "")
        .replace('\n', "\\n")
}

fn mailto_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push_str("%20"),
            b'\n' => out.push_str("%0A"),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

impl AppService {
    pub fn create_shift(
        &mut self,
        name: &str,
        start_minute: i64,
        end_minute: i64,
        grace_minutes: i64,
        workdays_mask: u8,
    ) -> AppResult<Shift> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let shift = Shift::new(
            name,
            start_minute,
            end_minute,
            grace_minutes,
            workdays_mask,
            now,
        )?;
        let subject_id = shift.id.to_string();
        let name = shift.name.clone();
        self.transact_audit(
            "attendance.shift_created",
            "shift",
            &subject_id,
            serde_json::json!({"name": name}),
            now,
            |tx| {
                tx.save_shift(&shift)?;
                Ok(shift.clone())
            },
        )
    }

    pub fn list_shifts(&self) -> AppResult<Vec<Shift>> {
        self.require_session_pub()?;
        Ok(self.store().list_shifts()?)
    }

    pub fn record_checkin(
        &mut self,
        employee_id: EmployeeId,
        date: BusinessDate,
        in_minute: i64,
        out_minute: i64,
        source: CheckinSource,
        note: Option<String>,
    ) -> AppResult<hragents_core::attendance::Checkin> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        // Fail closed when the employee does not exist or has exited.
        self.require_not_exited(employee_id)?;
        // One check-in per employee/day (store upsert key). Re-recording
        // the same payload is an idempotent retry (double-click) and
        // returns the stored row; different times must go through the
        // audited correction path instead of silently overwriting
        // evidence under a phantom id that was never persisted.
        if let Some(existing) = self
            .store()
            .list_checkins(&employee_id, date, date)?
            .into_iter()
            .find(|row| row.date == date)
        {
            if existing.in_minute == in_minute
                && existing.out_minute == out_minute
                && existing.source == source
                && existing.note == note
            {
                return Ok(existing);
            }
            return Err(AppError::Domain(
                hragents_core::error::DomainError::conflict(
                    "E_CHECKIN_EXISTS",
                    "a check-in already exists for this employee and date; correct it explicitly instead of re-recording",
                ),
            ));
        }
        let checkin = hragents_core::attendance::Checkin::record(
            employee_id,
            date,
            in_minute,
            out_minute,
            source,
            note,
            now,
        )?;
        let subject_id = checkin.id.to_string();
        self.transact_audit(
            "attendance.checkin_recorded",
            "checkin",
            &subject_id,
            serde_json::json!({
                "employee": employee_id.to_string(),
                "date": date.to_string(),
                "in_minute": in_minute,
                "out_minute": out_minute,
            }),
            now,
            |tx| {
                tx.save_checkin(&checkin)?;
                Ok(checkin.clone())
            },
        )
    }

    /// Correct an existing check-in's times or note. Audited with the
    /// operator's name; the date is immutable (delete and re-record to move
    /// a day).
    pub fn update_checkin(
        &mut self,
        checkin_id: hragents_core::ids::CheckinId,
        in_minute: i64,
        out_minute: i64,
        note: Option<String>,
    ) -> AppResult<hragents_core::attendance::Checkin> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let mut checkin = self.store().checkin(checkin_id)?;
        let previous_in_minute = checkin.in_minute;
        let previous_out_minute = checkin.out_minute;
        let updated = hragents_core::attendance::Checkin::record(
            checkin.employee_id,
            checkin.date,
            in_minute,
            out_minute,
            checkin.source,
            note,
            now,
        )?;
        checkin.in_minute = updated.in_minute;
        checkin.out_minute = updated.out_minute;
        checkin.note = updated.note;
        let subject_id = checkin.id.to_string();
        self.transact_audit(
            "attendance.checkin_corrected",
            "checkin",
            &subject_id,
            serde_json::json!({
                "employee": checkin.employee_id.to_string(),
                "date": checkin.date.to_string(),
                "in_minute": checkin.in_minute,
                "out_minute": checkin.out_minute,
                "previous_in_minute": previous_in_minute,
                "previous_out_minute": previous_out_minute,
            }),
            now,
            |tx| {
                tx.save_checkin(&checkin)?;
                Ok(checkin.clone())
            },
        )
    }

    pub fn delete_checkin(&mut self, checkin_id: hragents_core::ids::CheckinId) -> AppResult<()> {
        let now = UtcInstant::now();
        // Deleting attendance evidence needs a fresh sign-in.
        self.require_reauth_pub()?;
        let checkin = self.store().checkin(checkin_id)?;
        let subject_id = checkin.id.to_string();
        self.transact_audit(
            "attendance.checkin_deleted",
            "checkin",
            &subject_id,
            serde_json::json!({
                "employee": checkin.employee_id.to_string(),
                "date": checkin.date.to_string(),
                "in_minute": checkin.in_minute,
                "out_minute": checkin.out_minute,
            }),
            now,
            |tx| {
                tx.delete_checkin(checkin_id)?;
                Ok(())
            },
        )
    }

    pub fn list_checkins(
        &self,
        employee_id: hragents_core::ids::EmployeeId,
        year: i32,
        month: u32,
    ) -> AppResult<Vec<hragents_core::attendance::Checkin>> {
        self.require_session_pub()?;
        let start = hragents_core::time::BusinessDate::parse(&format!("{year:04}-{month:02}-01"))
            .map_err(|_| {
            AppError::Domain(DomainError::validation("E_MONTH", "month must be 1..=12"))
        })?;
        Ok(self
            .store()
            .list_checkins(&employee_id, start, start.end_of_month())?)
    }

    /// Import a month of check-ins from `employee_no,date,in,out`. Times are
    /// HH:MM in the company business day. All rows validate before one
    /// transaction writes the batch; a bad row writes nothing.
    pub fn import_attendance_csv(&mut self, csv: &str) -> AppResult<AttendanceCsvOutcome> {
        let now = UtcInstant::now();
        // Attendance feeds payroll preparation; the approver seat must
        // not prepare its own inputs through the bulk-import door.
        self.require_role(&[
            hragents_core::Role::HrOperator,
            hragents_core::Role::HrAdmin,
            hragents_core::Role::PayrollPreparer,
        ])?;
        self.require_active_pub()?;
        Self::check_csv_bounds(csv)?;
        // Keep raw line indices so reported error lines match the file
        // the operator sees, blank lines included.
        let mut lines = csv
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty());
        let (_, header) = lines.next().ok_or_else(|| {
            AppError::Domain(DomainError::validation("E_CSV_EMPTY", "CSV is empty"))
        })?;
        // Semicolon-delimited exports (id-ID Excel/timeclocks) sniff
        // from the header; dates accept day-first forms too.
        let delimiter = super::detect_csv_delimiter(header);
        let headers: Vec<String> = super::parse_csv_line_delim(header, delimiter)
            .into_iter()
            .map(|value| value.trim().trim_start_matches('\u{feff}').to_lowercase())
            .collect();
        let index = |name: &str| headers.iter().position(|header| header == name);
        for required in ["employee_no", "date", "in", "out"] {
            if index(required).is_none() {
                return Ok(AttendanceCsvOutcome {
                    imported: 0,
                    skipped: 0,
                    errors: vec![format!("missing required column: {required}")],
                });
            }
        }
        let employees = self.store().list_employees()?;
        let by_no: std::collections::BTreeMap<String, EmployeeId> = employees
            .into_iter()
            .map(|employee| (employee.employee_no, employee.id))
            .collect();
        let mut checkins = Vec::new();
        // Parsed candidates awaiting the existing-check-in classification,
        // which runs as ONE range query after the loop (not per row).
        let mut candidates: Vec<(usize, String, hragents_core::attendance::Checkin)> = Vec::new();
        let mut skipped = 0usize;
        let mut errors = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (raw_index, line) in lines {
            let line_number = raw_index - 1;
            let row = super::parse_csv_line_delim(line, delimiter);
            let value = |name: &str| {
                index(name)
                    .and_then(|position| row.get(position))
                    .map(|value| value.trim().to_owned())
                    .unwrap_or_default()
            };
            let employee_no = value("employee_no");
            let Some(employee_id) = by_no.get(&employee_no).copied() else {
                errors.push(format!(
                    "line {}: unknown employee_no {employee_no}",
                    line_number + 2
                ));
                continue;
            };
            let date = match super::parse_import_date(&value("date")) {
                Some(date) => date,
                None => {
                    errors.push(format!(
                        "line {}: date must be YYYY-MM-DD, DD/MM/YYYY, or DD-MM-YYYY",
                        line_number + 2
                    ));
                    continue;
                }
            };
            if !seen.insert((employee_id, date)) {
                errors.push(format!(
                    "line {}: duplicate employee/date {employee_no} {date}",
                    line_number + 2
                ));
                continue;
            }
            let in_minute = match parse_minutes(&value("in")) {
                Some(value) => value,
                None => {
                    errors.push(format!("line {}: in must be HH:MM", line_number + 2));
                    continue;
                }
            };
            let out_minute = match parse_minutes(&value("out")) {
                Some(value) => value,
                None => {
                    errors.push(format!("line {}: out must be HH:MM", line_number + 2));
                    continue;
                }
            };
            match hragents_core::attendance::Checkin::record(
                employee_id,
                date,
                in_minute,
                out_minute,
                CheckinSource::Import,
                None,
                now,
            ) {
                Ok(checkin) => candidates.push((line_number + 2, employee_no, checkin)),
                Err(error) => errors.push(format!("line {}: {error}", line_number + 2)),
            }
        }
        if !candidates.is_empty() {
            // Never silently overwrite an existing check-in (the manual
            // path refuses this too): identical rows are idempotent skips
            // on re-import, different times refuse the whole import. One
            // range query classifies every candidate.
            let fallback = now.business_date();
            let min_date = candidates
                .iter()
                .map(|(_, _, c)| c.date)
                .min()
                .unwrap_or(fallback);
            let max_date = candidates
                .iter()
                .map(|(_, _, c)| c.date)
                .max()
                .unwrap_or(fallback);
            let existing: std::collections::HashMap<(EmployeeId, BusinessDate), (i64, i64)> = self
                .store()
                .list_checkins_in_range(min_date, max_date)?
                .into_iter()
                .filter(|row| seen.contains(&(row.employee_id, row.date)))
                .map(|row| ((row.employee_id, row.date), (row.in_minute, row.out_minute)))
                .collect();
            for (line, employee_no, checkin) in candidates {
                match existing.get(&(checkin.employee_id, checkin.date)) {
                    Some(&(in_minute, out_minute))
                        if in_minute == checkin.in_minute && out_minute == checkin.out_minute =>
                    {
                        skipped += 1;
                    }
                    Some(_) => errors.push(format!(
                        "line {line}: a check-in already exists for {employee_no} {} with different times; correct it in Attendance instead of re-importing",
                        checkin.date
                    )),
                    None => checkins.push(checkin),
                }
            }
        }
        if !errors.is_empty() {
            return Ok(AttendanceCsvOutcome {
                imported: 0,
                skipped,
                errors,
            });
        }
        if checkins.is_empty() && skipped == 0 {
            return Ok(AttendanceCsvOutcome {
                imported: 0,
                skipped,
                errors: vec!["no data rows found".into()],
            });
        }
        let actor = self.require_active_pub()?.actor();
        let imported = checkins.len();
        self.store_mut().transact(|tx| {
            for checkin in &checkins {
                tx.save_checkin(checkin)?;
                tx.append_audit(
                    &actor,
                    "attendance.checkin_imported",
                    "checkin",
                    &checkin.employee_id.to_string(),
                    serde_json::json!({
                        "date": checkin.date.to_string(),
                        "in_minute": checkin.in_minute,
                        "out_minute": checkin.out_minute,
                        "source": "csv",
                    }),
                    now,
                )?;
            }
            Ok(())
        })?;
        Ok(AttendanceCsvOutcome {
            imported,
            skipped,
            errors: Vec::new(),
        })
    }

    /// Streaming attendance import from a dialog-approved file path,
    /// phased so the service lock is never held across the whole
    /// import: `begin` validates every row (and fingerprints the
    /// file), each `commit_attendance_file_chunk` call commits up to
    /// 2,000 rows in one transaction under a brief lock, and `finish`
    /// verifies the file hash and writes the completion receipt.
    /// Semantics match the string path: any invalid row refuses the
    /// whole import before anything is written; identical existing
    /// check-ins count as skipped, conflicting ones refuse.
    pub fn import_attendance_csv_file(
        &mut self,
        path: &std::path::Path,
    ) -> AppResult<AttendanceCsvOutcome> {
        let begin = self.begin_attendance_file_import(path)?;
        if !begin.errors.is_empty() || begin.rows_total == 0 {
            return Ok(AttendanceCsvOutcome {
                imported: 0,
                skipped: 0,
                errors: begin.errors,
            });
        }
        let mut imported = 0usize;
        let mut skipped = 0usize;
        let mut offset = 0usize;
        let mut chunks = 0usize;
        loop {
            let chunk = self.commit_attendance_file_chunk(
                path,
                &begin.file_sha256,
                offset,
                ATTENDANCE_IMPORT_CHUNK,
            )?;
            imported += chunk.inserted;
            skipped += chunk.skipped;
            chunks += 1;
            offset = chunk.next_offset;
            if chunk.done {
                break;
            }
        }
        self.finish_attendance_file_import(path, &begin.file_sha256, imported, skipped, chunks)?;
        Ok(AttendanceCsvOutcome {
            imported,
            skipped,
            errors: Vec::new(),
        })
    }

    /// Pass 1 (briefly locked in phased use): validate every row,
    /// fingerprint the file, and classify existing-checkin conflicts
    /// (identical = will skip, different = refuse) before any write.
    pub fn begin_attendance_file_import(
        &mut self,
        path: &std::path::Path,
    ) -> AppResult<AttendanceImportBeginView> {
        use sha2::{Digest, Sha256};
        use std::io::{BufRead, BufReader};

        self.require_role(&[
            hragents_core::Role::HrOperator,
            hragents_core::Role::HrAdmin,
            hragents_core::Role::PayrollPreparer,
        ])?;
        self.require_active_pub()?;
        let now = UtcInstant::now();
        let metadata = std::fs::metadata(path)
            .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
        if metadata.len() > MAX_ATTENDANCE_FILE_BYTES {
            return Err(AppError::Domain(DomainError::validation(
                "E_CSV_TOO_LARGE",
                "attendance CSV file exceeds the 512 MB limit",
            )));
        }
        let by_no: std::collections::BTreeMap<String, EmployeeId> = self
            .store()
            .list_employees()?
            .into_iter()
            .map(|employee| (employee.employee_no, employee.id))
            .collect();
        let mut hasher = Sha256::new();
        let mut errors: Vec<String> = Vec::new();
        let mut error_total = 0usize;
        let push_error = |errors: &mut Vec<String>, total: &mut usize, message: String| {
            *total += 1;
            if errors.len() < ATTENDANCE_ERROR_CAP {
                errors.push(message);
            }
        };
        let mut seen: std::collections::HashSet<(EmployeeId, BusinessDate)> =
            std::collections::HashSet::new();
        let mut min_date: Option<BusinessDate> = None;
        let mut max_date: Option<BusinessDate> = None;
        let mut rows_total = 0usize;
        let mut delimiter = ',';
        let mut header_indexes: Option<[usize; 4]> = None;
        {
            let file = std::fs::File::open(path)
                .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
            let reader = BufReader::new(file);
            for (raw_index, line) in reader.lines().enumerate() {
                let line = line
                    .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
                hasher.update(line.as_bytes());
                hasher.update(b"\n");
                if line.trim().is_empty() {
                    continue;
                }
                if header_indexes.is_none() {
                    delimiter = super::detect_csv_delimiter(&line);
                    let headers: Vec<String> = super::parse_csv_line_delim(&line, delimiter)
                        .into_iter()
                        .map(|value| value.trim().trim_start_matches('\u{feff}').to_lowercase())
                        .collect();
                    let find = |name: &str| headers.iter().position(|h| h == name);
                    let required = ["employee_no", "date", "in", "out"];
                    if let Some(missing) = required.iter().find(|name| find(name).is_none()) {
                        return Ok(AttendanceImportBeginView {
                            file_sha256: hragents_core::audit::hex_sha256(&hasher.finalize()),
                            rows_total: 0,
                            errors: vec![format!("missing required column: {missing}")],
                        });
                    }
                    header_indexes = Some([
                        find("employee_no").unwrap(),
                        find("date").unwrap(),
                        find("in").unwrap(),
                        find("out").unwrap(),
                    ]);
                    continue;
                }
                rows_total += 1;
                if rows_total > MAX_ATTENDANCE_FILE_ROWS {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_CSV_TOO_LARGE",
                        "attendance CSV file exceeds the 1,000,000 row limit",
                    )));
                }
                let indexes = header_indexes.unwrap();
                let row = super::parse_csv_line_delim(&line, delimiter);
                let get = |position: usize| {
                    row.get(position)
                        .map(|value| value.trim().to_owned())
                        .unwrap_or_default()
                };
                let line_number = raw_index + 1;
                let employee_no = get(indexes[0]);
                let Some(employee_id) = by_no.get(&employee_no).copied() else {
                    push_error(
                        &mut errors,
                        &mut error_total,
                        format!("line {line_number}: unknown employee_no {employee_no}"),
                    );
                    continue;
                };
                let Some(date) = super::parse_import_date(&get(indexes[1])) else {
                    push_error(
                        &mut errors,
                        &mut error_total,
                        format!(
                            "line {line_number}: date must be YYYY-MM-DD, DD/MM/YYYY, or DD-MM-YYYY"
                        ),
                    );
                    continue;
                };
                if !seen.insert((employee_id, date)) {
                    push_error(
                        &mut errors,
                        &mut error_total,
                        format!("line {line_number}: duplicate employee/date {employee_no} {date}"),
                    );
                    continue;
                }
                min_date = Some(min_date.map_or(date, |current| current.min(date)));
                max_date = Some(max_date.map_or(date, |current| current.max(date)));
                let in_minute = parse_minutes(&get(indexes[2]));
                let out_minute = parse_minutes(&get(indexes[3]));
                match (in_minute, out_minute) {
                    (None, _) => push_error(
                        &mut errors,
                        &mut error_total,
                        format!("line {line_number}: in must be HH:MM"),
                    ),
                    (_, None) => push_error(
                        &mut errors,
                        &mut error_total,
                        format!("line {line_number}: out must be HH:MM"),
                    ),
                    (Some(in_minute), Some(out_minute)) => {
                        if let Err(error) = hragents_core::attendance::Checkin::record(
                            employee_id,
                            date,
                            in_minute,
                            out_minute,
                            CheckinSource::Import,
                            None,
                            now,
                        ) {
                            push_error(
                                &mut errors,
                                &mut error_total,
                                format!("line {line_number}: {error}"),
                            );
                        }
                    }
                }
            }
        }
        let file_sha256 = hragents_core::audit::hex_sha256(&hasher.finalize());
        if header_indexes.is_none() {
            return Ok(AttendanceImportBeginView {
                file_sha256,
                rows_total: 0,
                errors: vec!["CSV is empty".into()],
            });
        }
        if rows_total == 0 && error_total == 0 {
            return Ok(AttendanceImportBeginView {
                file_sha256,
                rows_total: 0,
                errors: vec!["no data rows found".into()],
            });
        }
        if error_total == 0
            && let (Some(min_date), Some(max_date)) = (min_date, max_date)
        {
            // Existing-conflict classification is part of validation:
            // identical rows will skip, conflicting rows refuse here,
            // before anything is written.
            let mut existing: std::collections::HashMap<(EmployeeId, BusinessDate), (i64, i64)> =
                std::collections::HashMap::new();
            for checkin in self.store.list_checkins_in_range(min_date, max_date)? {
                if seen.contains(&(checkin.employee_id, checkin.date)) {
                    existing.insert(
                        (checkin.employee_id, checkin.date),
                        (checkin.in_minute, checkin.out_minute),
                    );
                }
            }
            let conflicting_pairs: Vec<(usize, String, BusinessDate)> = {
                let file = std::fs::File::open(path)
                    .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
                let reader = BufReader::new(file);
                let indexes = header_indexes.unwrap();
                let mut found = Vec::new();
                let mut first_line = true;
                for (raw_index, line) in reader.lines().enumerate() {
                    let line = line.map_err(|error| {
                        AppError::Export(format!("read attendance file: {error}"))
                    })?;
                    if line.trim().is_empty() {
                        continue;
                    }
                    if first_line {
                        first_line = false;
                        continue;
                    }
                    let row = super::parse_csv_line_delim(&line, delimiter);
                    let get = |position: usize| {
                        row.get(position)
                            .map(|value| value.trim().to_owned())
                            .unwrap_or_default()
                    };
                    let (Some(employee_id), Some(date)) = (
                        by_no.get(&get(indexes[0])).copied(),
                        super::parse_import_date(&get(indexes[1])),
                    ) else {
                        continue;
                    };
                    if let Some(&(in_minute, out_minute)) = existing.get(&(employee_id, date))
                        && (parse_minutes(&get(indexes[2])) != Some(in_minute)
                            || parse_minutes(&get(indexes[3])) != Some(out_minute))
                    {
                        found.push((raw_index + 1, get(indexes[0]), date));
                    }
                }
                found
            };
            for (line_number, employee_no, date) in conflicting_pairs {
                push_error(
                    &mut errors,
                    &mut error_total,
                    format!(
                        "line {line_number}: a check-in already exists for {employee_no} {date} with different times; correct it in Attendance instead of re-importing"
                    ),
                );
            }
        }
        if error_total > errors.len() {
            errors.push(format!(
                "\u{2026}and {} more error(s)",
                error_total - errors.len()
            ));
        }
        Ok(AttendanceImportBeginView {
            file_sha256,
            rows_total,
            errors,
        })
    }

    /// One chunk of a phased import (briefly locked): re-reads the file
    /// from `data_row_offset`, commits up to `max_rows` rows in one
    /// transaction with one chunk receipt. Existing check-ins are
    /// re-classified authoritatively inside the chunk (never from
    /// begin-time snapshots), so edits between chunks cannot be
    /// silently overwritten. For files up to 64 MB the whole-file hash
    /// is verified before committing (a changed file aborts the chunk).
    pub fn commit_attendance_file_chunk(
        &mut self,
        path: &std::path::Path,
        expected_sha256: &str,
        data_row_offset: usize,
        max_rows: usize,
    ) -> AppResult<AttendanceImportChunkView> {
        use sha2::{Digest, Sha256};
        use std::io::{BufRead, BufReader};

        self.require_role(&[
            hragents_core::Role::HrOperator,
            hragents_core::Role::HrAdmin,
            hragents_core::Role::PayrollPreparer,
        ])?;
        self.require_active_pub()?;
        let now = UtcInstant::now();
        let metadata = std::fs::metadata(path)
            .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
        let verify_hash = metadata.len() <= 64 * 1024 * 1024;
        let by_no: std::collections::BTreeMap<String, EmployeeId> = self
            .store()
            .list_employees()?
            .into_iter()
            .map(|employee| (employee.employee_no, employee.id))
            .collect();
        let mut hasher = Sha256::new();
        let mut delimiter = ',';
        let mut indexes: Option<[usize; 4]> = None;
        let mut seen_rows = 0usize;
        let mut collected: Vec<hragents_core::attendance::Checkin> = Vec::new();
        let mut done = true;
        {
            let file = std::fs::File::open(path)
                .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
            let reader = BufReader::new(file);
            for line in reader.lines() {
                let line = line
                    .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
                if verify_hash {
                    hasher.update(line.as_bytes());
                    hasher.update(b"\n");
                }
                if line.trim().is_empty() {
                    continue;
                }
                if indexes.is_none() {
                    delimiter = super::detect_csv_delimiter(&line);
                    let headers: Vec<String> = super::parse_csv_line_delim(&line, delimiter)
                        .into_iter()
                        .map(|value| value.trim().trim_start_matches('\u{feff}').to_lowercase())
                        .collect();
                    let find = |name: &str| headers.iter().position(|h| h == name);
                    indexes = Some([
                        find("employee_no").unwrap_or(0),
                        find("date").unwrap_or(0),
                        find("in").unwrap_or(0),
                        find("out").unwrap_or(0),
                    ]);
                    continue;
                }
                if seen_rows < data_row_offset {
                    seen_rows += 1;
                    continue;
                }
                if collected.len() >= max_rows.max(1) {
                    done = false;
                    break;
                }
                // (loop completion without break = EOF = done stays true)
                seen_rows += 1;
                let indexes = indexes.unwrap();
                let row = super::parse_csv_line_delim(&line, delimiter);
                let get = |position: usize| {
                    row.get(position)
                        .map(|value| value.trim().to_owned())
                        .unwrap_or_default()
                };
                // Begin validated the file; a row that no longer parses
                // means the file changed — the hash check below (small
                // files) or finish verification catches it. Skip-shape
                // failures abort the chunk rather than guessing.
                let employee_id = by_no.get(&get(indexes[0])).copied().ok_or_else(|| {
                    AppError::Export(
                        "attendance file changed during import (unknown employee)".into(),
                    )
                })?;
                let date = super::parse_import_date(&get(indexes[1])).ok_or_else(|| {
                    AppError::Export("attendance file changed during import (bad date)".into())
                })?;
                collected.push(hragents_core::attendance::Checkin::record(
                    employee_id,
                    date,
                    parse_minutes(&get(indexes[2])).ok_or_else(|| {
                        AppError::Export(
                            "attendance file changed during import (bad in time)".into(),
                        )
                    })?,
                    parse_minutes(&get(indexes[3])).ok_or_else(|| {
                        AppError::Export(
                            "attendance file changed during import (bad out time)".into(),
                        )
                    })?,
                    CheckinSource::Import,
                    None,
                    now,
                )?);
            }
        }
        if verify_hash {
            let actual = hragents_core::audit::hex_sha256(&hasher.finalize());
            if actual != expected_sha256 {
                return Err(AppError::Export(
                    "attendance file changed during import; re-run the import".into(),
                ));
            }
        }
        let next_offset = data_row_offset + collected.len();
        let actor = self.require_active_pub()?.actor();
        let mut inserted = 0usize;
        let mut skipped = 0usize;
        let mut to_insert: Vec<hragents_core::attendance::Checkin> = Vec::new();
        for checkin in collected {
            let existing =
                self.store()
                    .list_checkins(&checkin.employee_id, checkin.date, checkin.date)?;
            match existing.into_iter().find(|row| row.date == checkin.date) {
                Some(row)
                    if row.in_minute == checkin.in_minute
                        && row.out_minute == checkin.out_minute =>
                {
                    skipped += 1;
                }
                Some(_) => {
                    return Err(AppError::Domain(DomainError::conflict(
                        "E_CHECKIN_EXISTS",
                        format!(
                            "check-in for {} on {} changed during import; re-run the import",
                            checkin.employee_id, checkin.date
                        ),
                    )));
                }
                None => {
                    inserted += 1;
                    to_insert.push(checkin);
                }
            }
        }
        if !to_insert.is_empty() || skipped > 0 {
            let file_sha256 = expected_sha256.to_owned();
            self.store_mut().transact(|tx| {
                for checkin in &to_insert {
                    tx.save_checkin(checkin)?;
                }
                tx.append_audit(
                    &actor,
                    "attendance.import_chunk",
                    "attendance_import",
                    &file_sha256,
                    serde_json::json!({
                        "offset": data_row_offset,
                        "inserted": inserted,
                        "skipped": skipped,
                        "file_sha256": file_sha256,
                    }),
                    now,
                )?;
                Ok(())
            })?;
        }
        Ok(AttendanceImportChunkView {
            inserted,
            skipped,
            next_offset,
            done,
        })
    }

    /// Final leg of a phased import: whole-file hash re-verification
    /// (large files) + completion receipt.
    pub fn finish_attendance_file_import(
        &mut self,
        path: &std::path::Path,
        expected_sha256: &str,
        imported: usize,
        skipped: usize,
        chunks: usize,
    ) -> AppResult<()> {
        use sha2::{Digest, Sha256};
        use std::io::{BufRead, BufReader};

        self.require_active_pub()?;
        let metadata = std::fs::metadata(path)
            .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
        if metadata.len() <= 64 * 1024 * 1024 {
            let mut hasher = Sha256::new();
            let file = std::fs::File::open(path)
                .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
            for line in BufReader::new(file).lines() {
                let line = line
                    .map_err(|error| AppError::Export(format!("read attendance file: {error}")))?;
                hasher.update(line.as_bytes());
                hasher.update(b"\n");
            }
            let actual = hragents_core::audit::hex_sha256(&hasher.finalize());
            if actual != expected_sha256 {
                return Err(AppError::Export(
                    "attendance file changed during import; re-run the import".into(),
                ));
            }
        }
        self.append_audit(
            "attendance.import_completed",
            "attendance_import",
            expected_sha256,
            serde_json::json!({
                "file_sha256": expected_sha256,
                "imported": imported,
                "skipped": skipped,
                "chunks": chunks,
            }),
            UtcInstant::now(),
        )?;
        Ok(())
    }

    pub fn attendance_summary(
        &self,
        employee_id: EmployeeId,
        shift_id: Option<ShiftId>,
        year: i32,
        month: u32,
    ) -> AppResult<hragents_core::attendance::AttendanceSummary> {
        self.require_session_pub()?;
        let shifts = self.store().list_shifts()?;
        // Explicit override wins; otherwise the employee's assigned
        // shift; otherwise the company default (first defined). The
        // employee must exist: a summary for a bogus id is an error,
        // not a default-shift report for nobody.
        let employee = self.store().employee(employee_id)?;
        let requested = shift_id.or(employee.shift_id);
        let shift = match requested {
            Some(id) => shifts
                .into_iter()
                .find(|shift| shift.id == id)
                .ok_or_else(|| {
                    AppError::Domain(DomainError::NotFound {
                        entity: "shift",
                        id: id.to_string(),
                    })
                })?,
            None => shifts.into_iter().next().ok_or_else(|| {
                AppError::Domain(hragents_core::error::DomainError::validation(
                    "E_NO_SHIFT",
                    "create a shift before summarising attendance",
                ))
            })?,
        };
        let month_start =
            BusinessDate::parse(&format!("{year:04}-{month:02}-01")).map_err(|_| {
                AppError::Domain(hragents_core::error::DomainError::validation(
                    "E_MONTH",
                    "month must be 1..=12",
                ))
            })?;
        let calendar = self.work_calendar()?;
        let workdays = calendar.working_days_in_month(month_start);
        let month_end = month_start.end_of_month();
        let end = month_start.end_of_month();
        let checkins: Vec<_> = self
            .store()
            .list_checkins(&employee_id, month_start, end)?
            .into_iter()
            .filter(|checkin| calendar.is_workday(checkin.date))
            .collect();
        let mut summary =
            attendance::summarize_month(employee_id, year, month, &shift, &checkins, workdays);
        // Approved leave is an excused absence, not an unexplained one. The
        // summary is used by HR to spot missing check-ins, so subtract leave
        // workdays that overlap this month.
        let leave_x2: i32 = self
            .store()
            .list_leave_requests(Some(hragents_core::leave::LeaveStatus::Approved))?
            .into_iter()
            .filter(|request| request.employee_id == employee_id)
            .filter(|request| request.end_date >= month_start)
            .filter(|request| request.start_date <= month_end)
            .map(|request| {
                calendar.leave_workdays_x2(
                    request.start_date.max(month_start),
                    request.end_date.min(month_end),
                    request.half_day_start,
                    request.half_day_end,
                )
            })
            .sum();
        summary.absent_days = summary
            .absent_days
            .saturating_sub(u32::try_from(leave_x2.max(0) / 2).unwrap_or(0));
        Ok(summary)
    }

    pub fn set_job_status(
        &mut self,
        job_id: JobId,
        status: &str,
    ) -> AppResult<hragents_core::hiring::Job> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let next = job_status_from_str(status)?;
        let mut job = self.store().job(job_id)?;
        let allowed = match (&job.status, &next) {
            (current, next) if current == next => true,
            // Draft requisitions are published only through the FPPK
            // approval decision (decide_job_requisition), never here.
            (JobStatus::Draft, _) => false,
            (JobStatus::Closed, JobStatus::Open) => true,
            (JobStatus::Open, JobStatus::Paused) => true,
            (JobStatus::Open, JobStatus::Closed) => true,
            (JobStatus::Paused, JobStatus::Open) => true,
            (JobStatus::Paused, JobStatus::Closed) => true,
            _ => false,
        };
        if !allowed {
            return Err(AppError::Domain(
                hragents_core::error::DomainError::conflict(
                    "E_JOB_TRANSITION",
                    "that job status change is not allowed",
                ),
            ));
        }
        job.status = next;
        let subject_id = job.id.to_string();
        self.transact_audit(
            "job.status_changed",
            "job",
            &subject_id,
            serde_json::json!({"status": status}),
            now,
            |tx| {
                tx.save_job(&job)?;
                Ok(job.clone())
            },
        )
    }

    pub fn advance_application(
        &mut self,
        application_id: ApplicationId,
        stage: &str,
    ) -> AppResult<hragents_core::hiring::Application> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let to = stage_from_str(stage)?;
        let mut application = self.store().application(application_id)?;
        // Withdrawing consent stops processing, offers included: advancing a
        // withdrawn candidate (the agent path included) is refused here so
        // every surface enforces the same rule.
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        let candidate = self.store().candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; this application cannot be processed",
            )));
        }
        if to == hragents_core::hiring::ApplicationStage::Offer {
            let job = self.store().job(application.job_id)?;
            if job.status != hragents_core::hiring::JobStatus::Open {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_JOB_CLOSED",
                    "the job for this application is not open; reopen the job before moving to offer",
                )));
            }
        }
        application.advance(to, now)?;
        let subject_id = application.id.to_string();
        self.transact_audit(
            "application.advanced",
            "application",
            &subject_id,
            serde_json::json!({"stage": stage}),
            now,
            |tx| {
                tx.save_application(&application)?;
                Ok(application.clone())
            },
        )
    }

    pub fn company_report(&self) -> AppResult<CompanyReport> {
        self.company_report_year(None)
    }

    /// Company report optionally scoped to a calendar year (payroll
    /// cost rows and leave-recap counts only; headcount and the hiring
    /// funnel stay current-state). `None` is the historic all-time view.
    pub fn company_report_year(&self, year: Option<i32>) -> AppResult<CompanyReport> {
        self.require_session_pub()?;
        let year_range = match year {
            Some(year) if (2000..=2100).contains(&year) => Some((
                BusinessDate::parse(&format!("{year}-01-01")).map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_REPORT_YEAR",
                        "the report year is not a valid calendar year",
                    ))
                })?,
                BusinessDate::parse(&format!("{year}-12-31")).map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_REPORT_YEAR",
                        "the report year is not a valid calendar year",
                    ))
                })?,
            )),
            Some(_) => {
                return Err(AppError::Domain(DomainError::validation(
                    "E_REPORT_YEAR",
                    "the report year must be between 2000 and 2100",
                )));
            }
            None => None,
        };
        let employees = self.store().list_employees()?;
        let mut units: Vec<(String, u32)> = Vec::new();
        for employee in &employees {
            if matches!(
                employee.status,
                hragents_core::people::EmploymentStatus::Exited
            ) {
                continue;
            }
            units.push((employee.org_unit.clone(), 1));
        }
        let headcount = reports::headcount_by_org(units);
        let total_active = headcount.iter().map(|row| row.active).sum();

        // Newest 12 approved/computed runs (header-only pages, no
        // whole-table hydrate); truncation is reported, not silent.
        let mut payroll_cost: Vec<PayrollCostRow> = Vec::new();
        let mut payroll_cost_truncated = false;
        {
            let mut offset = 0usize;
            'outer: loop {
                let (page, total) = self.store().list_payroll_run_summaries_paged(100, offset)?;
                if page.is_empty() {
                    break;
                }
                for run in &page {
                    if let Some(year) = year
                        && run.period.year() != year
                    {
                        continue;
                    }
                    if !matches!(
                        run.status,
                        hragents_core::payroll::RunStatus::Approved
                            | hragents_core::payroll::RunStatus::Computed
                    ) {
                        continue;
                    }
                    if payroll_cost.len() >= 12 {
                        payroll_cost_truncated = true;
                        break 'outer;
                    }
                    payroll_cost.push(PayrollCostRow {
                        year: run.period.year(),
                        month: run.period.month(),
                        employees: run.totals.employees as u32,
                        net_sen: run.totals.net.sen(),
                    });
                }
                offset += page.len();
                if offset >= total {
                    break;
                }
            }
        }

        // ONE grouped SQL aggregation for the whole roster (was: every
        // request scanned per employee, capped at the first 200).
        let recap_counts: std::collections::HashMap<_, (u32, u32)> = self
            .store()
            .leave_recap_counts(year_range)?
            .into_iter()
            .map(|(employee_id, approved, pending)| (employee_id, (approved, pending)))
            .collect();
        let mut leave_recap: Vec<LeaveRecapRow> = Vec::new();
        for employee in &employees {
            let (approved, pending) = recap_counts.get(&employee.id).copied().unwrap_or((0, 0));
            if approved > 0 || pending > 0 {
                leave_recap.push(LeaveRecapRow {
                    employee_id: employee.id,
                    employee_no: employee.employee_no.clone(),
                    full_name: employee.full_name.clone(),
                    approved,
                    pending,
                });
            }
        }

        let jobs = self.store().list_jobs()?;
        let mut hiring_funnel: Vec<HiringFunnelRow> = Vec::new();
        for job in &jobs {
            let applications = self.store().list_applications(Some(job.id))?;
            let interviewed = applications
                .iter()
                .filter(|application| {
                    matches!(
                        application.stage,
                        ApplicationStage::Interview
                            | ApplicationStage::Offer
                            | ApplicationStage::Hired
                    )
                })
                .count() as u32;
            let offered = applications
                .iter()
                .filter(|application| {
                    matches!(
                        application.stage,
                        ApplicationStage::Offer | ApplicationStage::Hired
                    )
                })
                .count() as u32;
            let hired = applications
                .iter()
                .filter(|application| matches!(application.stage, ApplicationStage::Hired))
                .count() as u32;
            hiring_funnel.push(HiringFunnelRow {
                job_id: job.id.to_string(),
                title: job.title.clone(),
                applied: applications.len() as u32,
                interviewed,
                offered,
                hired,
            });
        }

        Ok(CompanyReport {
            headcount,
            total_active,
            payroll_cost,
            payroll_cost_truncated,
            leave_recap,
            hiring_funnel,
        })
    }

    pub fn org_tree(&self) -> AppResult<Vec<(String, String, String)>> {
        self.require_session_pub()?;
        Ok(self.store().org_tree()?)
    }

    pub fn message_mailto(&self, message_id: MessageId) -> AppResult<String> {
        self.require_session_pub()?;
        let messages = self.store().list_messages(None)?;
        let message = messages
            .into_iter()
            .find(|candidate| candidate.id == message_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "message",
                    id: message_id.to_string(),
                })
            })?;
        let candidates = self.store().list_candidates()?;
        let to = candidates
            .iter()
            .find(|candidate| candidate.id == message.candidate_id)
            .and_then(|candidate| candidate.email.clone())
            .unwrap_or_default();
        let subject = mailto_escape(message.subject.as_deref().unwrap_or(""));
        let body = mailto_escape(&message.body);
        Ok(format!("mailto:{to}?subject={subject}&body={body}"))
    }

    pub fn interview_ics(&self, proposal_id: hragents_core::ids::ScheduleId) -> AppResult<String> {
        self.require_session_pub()?;
        let proposals = self.store().list_schedule_proposals(None)?;
        let proposal = proposals
            .into_iter()
            .find(|item| item.id == proposal_id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "schedule",
                    id: proposal_id.to_string(),
                })
            })?;
        let index = proposal.confirmed_index.ok_or_else(|| {
            AppError::Domain(hragents_core::error::DomainError::validation(
                "E_NOT_CONFIRMED",
                "confirm an interview slot before exporting a calendar file",
            ))
        })?;
        let slot = proposal.slots.get(index).ok_or_else(|| {
            AppError::Domain(hragents_core::error::DomainError::validation(
                "E_NO_SLOT",
                "this proposal has no time slot yet",
            ))
        })?;
        let starts = chrono::DateTime::from_timestamp_millis(slot.starts_at.millis())
            .ok_or_else(|| AppError::Export("invalid interview timestamp".into()))?;
        let ends = starts + chrono::Duration::minutes(i64::from(slot.duration_minutes));
        let stamp = chrono::DateTime::from_timestamp_millis(UtcInstant::now().millis())
            .ok_or_else(|| AppError::Export("invalid clock".into()))?;
        let mut ics = String::new();
        ics.push_str("BEGIN:VCALENDAR\r\n");
        ics.push_str("VERSION:2.0\r\n");
        ics.push_str("PRODID:-//HRAgents//Interview//EN\r\n");
        ics.push_str("CALSCALE:GREGORIAN\r\n");
        ics.push_str("BEGIN:VEVENT\r\n");
        ics.push_str(&format!("UID:{}@hragents.local\r\n", proposal.id));
        ics.push_str(&format!("DTSTAMP:{}\r\n", stamp.format("%Y%m%dT%H%M%SZ")));
        ics.push_str(&format!("DTSTART:{}\r\n", starts.format("%Y%m%dT%H%M%SZ")));
        ics.push_str(&format!("DTEND:{}\r\n", ends.format("%Y%m%dT%H%M%SZ")));
        ics.push_str(&format!("SUMMARY:{}\r\n", ics_escape("Interview")));
        ics.push_str(&format!(
            "LOCATION:{}\r\n",
            ics_escape(slot.location.as_deref().unwrap_or(""))
        ));
        ics.push_str("END:VEVENT\r\nEND:VCALENDAR\r\n");
        Ok(ics)
    }

    pub fn employee_file(&self, employee_id: EmployeeId) -> AppResult<serde_json::Value> {
        self.require_session_pub()?;
        let employee = self.store().employee(employee_id)?;
        let contracts = self
            .store()
            .list_contracts()?
            .into_iter()
            .filter(|contract| contract.employee_id == employee_id)
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "employee": employee,
            "contracts": contracts,
        }))
    }
}
