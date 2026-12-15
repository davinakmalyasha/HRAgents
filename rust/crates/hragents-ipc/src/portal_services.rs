//! Attendance portal services: operator-maintained geofence config,
//! employee PIN credentials, employee-authenticated login/punch/attendance
//! (called by the embedded portal HTTP server), and the HR punch review
//! queue that materializes approved punches into attendance check-ins.

use super::{AppError, AppResult, AppService};
use hragents_core::attendance::{
    AttendancePortalConfig, Checkin, CheckinSource, EmployeePortalCredential, PortalPunch,
    PunchKind, PunchStatus, business_minute_of_day, nearest_geofence,
};
use hragents_core::audit::AuditActor;
use hragents_core::error::DomainError;
use hragents_core::ids::{EmployeeId, PunchId};
use hragents_core::password::{hash_pin, verify_password};
use hragents_core::people::EmploymentStatus;
use hragents_core::time::{BusinessDate, UtcInstant};
use serde::{Deserialize, Serialize};

pub const PORTAL_CONFIG_KEY: &str = "attendance.portal";

fn portal_actor() -> AuditActor {
    AuditActor::system("employee_portal")
}

fn validation(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::validation(code, message))
}

fn conflict(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::conflict(code, message))
}

fn random_digits(len: usize) -> String {
    let mut out = String::with_capacity(len);
    let mut buffer = [0u8; 16];
    while out.len() < len {
        getrandom::fill(&mut buffer).expect("os randomness");
        for byte in buffer {
            out.push(char::from(b'0' + (byte % 10)));
            if out.len() == len {
                break;
            }
        }
    }
    out
}

/// Metadata the HR screen shows for one employee credential.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortalCredentialView {
    pub employee_id: EmployeeId,
    pub employee_no: String,
    pub full_name: String,
    pub active: bool,
    pub locked: bool,
    pub last_login_at: Option<UtcInstant>,
    pub created_at: UtcInstant,
}

/// One issued PIN (returned once; only its Argon2 hash is stored).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortalPinIssued {
    pub employee_id: EmployeeId,
    pub employee_no: String,
    pub full_name: String,
    pub pin: String,
}

/// Result of a successful employee portal punch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortalPunchResult {
    pub punch: PortalPunch,
    pub location_name: String,
    pub radius_m: u32,
    pub distance_m: f64,
}

/// Punch row for the HR review inbox (employee names joined in).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortalPunchView {
    #[serde(flatten)]
    pub punch: PortalPunch,
    pub employee_no: String,
    pub employee_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortalEmployeeView {
    pub employee_id: EmployeeId,
    pub employee_no: String,
    pub full_name: String,
    pub job_title: String,
    pub org_unit: String,
}

impl AppService {
    // ------------------------------------------------------------------
    // Operator: portal config + credentials
    // ------------------------------------------------------------------

    pub fn attendance_portal_config(&self) -> AppResult<AttendancePortalConfig> {
        self.require_session_pub()?;
        self.read_portal_config()
    }

    pub(crate) fn read_portal_config(&self) -> AppResult<AttendancePortalConfig> {
        let config = self
            .store()
            .setting(PORTAL_CONFIG_KEY)?
            .and_then(|value| serde_json::from_value::<AttendancePortalConfig>(value).ok())
            .unwrap_or_default();
        Ok(config)
    }

    pub fn save_attendance_portal_config(
        &mut self,
        config: AttendancePortalConfig,
    ) -> AppResult<AttendancePortalConfig> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        config.validate()?;
        let value =
            serde_json::to_value(&config).map_err(|error| AppError::Export(error.to_string()))?;
        self.transact_audit(
            "attendance_portal.config_saved",
            "attendance_portal",
            "config",
            serde_json::json!({
                "enabled": config.enabled,
                "port": config.port,
                "locations": config.locations.len(),
            }),
            now,
            |tx| {
                tx.set_setting(PORTAL_CONFIG_KEY, &value, now)?;
                Ok(())
            },
        )?;
        Ok(config)
    }

    pub fn set_employee_portal_pin(
        &mut self,
        employee_id: EmployeeId,
        pin: Option<String>,
    ) -> AppResult<PortalPinIssued> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let employee = self.store().employee(employee_id)?;
        if employee.status == EmploymentStatus::Exited {
            return Err(conflict(
                "E_EMPLOYEE_EXITED",
                "an exited employee cannot use the attendance portal",
            ));
        }
        let pin = match pin {
            Some(value) => {
                let trimmed = value.trim().to_owned();
                if !(4..=8).contains(&trimmed.chars().count())
                    || !trimmed.chars().all(|c| c.is_ascii_digit())
                {
                    return Err(validation(
                        "E_PORTAL_PIN",
                        "a portal PIN must be 4-8 digits",
                    ));
                }
                trimmed
            }
            None => random_digits(6),
        };
        let hash = hash_pin(&pin)
            .map_err(|error| validation("E_PORTAL_PIN", format!("hash PIN: {error}")))?;
        let existing = self.store().portal_credential(employee_id)?;
        let credential = EmployeePortalCredential {
            employee_id,
            pin_hash: hash,
            active: true,
            failed_attempts: 0,
            locked_until: None,
            last_login_at: existing.as_ref().and_then(|item| item.last_login_at),
            created_at: existing.map(|item| item.created_at).unwrap_or(now),
        };
        let actor = portal_actor();
        let credential_for_tx = credential.clone();
        self.store_mut().transact(|tx| {
            tx.save_employee_portal_credential(&credential_for_tx)?;
            tx.append_audit(
                &actor,
                "portal.pin_issued",
                "employee",
                &employee.id.to_string(),
                serde_json::json!({"employee_no": employee.employee_no}),
                now,
            )?;
            Ok(())
        })?;
        Ok(PortalPinIssued {
            employee_id,
            employee_no: employee.employee_no,
            full_name: employee.full_name,
            pin,
        })
    }

    pub fn revoke_employee_portal_credential(&mut self, employee_id: EmployeeId) -> AppResult<()> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let employee = self.store().employee(employee_id)?;
        let Some(mut credential) = self.store().portal_credential(employee_id)? else {
            return Err(validation(
                "E_PORTAL_PIN",
                "this employee has no portal credential to revoke",
            ));
        };
        credential.active = false;
        credential.locked_until = None;
        let actor = portal_actor();
        self.store_mut().transact(|tx| {
            tx.save_employee_portal_credential(&credential)?;
            tx.append_audit(
                &actor,
                "portal.pin_revoked",
                "employee",
                &employee_id.to_string(),
                serde_json::json!({"employee_no": employee.employee_no}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }

    pub fn employee_portal_status(&self) -> AppResult<Vec<PortalCredentialView>> {
        self.require_session_pub()?;
        let now = UtcInstant::now();
        let employees = self.store().list_employees()?;
        let mut out = Vec::new();
        for credential in self.store().list_portal_credentials()? {
            if let Some(employee) = employees.iter().find(|e| e.id == credential.employee_id) {
                out.push(PortalCredentialView {
                    employee_id: credential.employee_id,
                    employee_no: employee.employee_no.clone(),
                    full_name: employee.full_name.clone(),
                    active: credential.active,
                    locked: credential.is_locked(now),
                    last_login_at: credential.last_login_at,
                    created_at: credential.created_at,
                });
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------------
    // Portal-facing (employee-authenticated by PIN; no operator session)
    // ------------------------------------------------------------------

    pub fn portal_login(&mut self, employee_no: &str, pin: &str) -> AppResult<PortalEmployeeView> {
        let now = UtcInstant::now();
        let generic = || validation("E_PORTAL_LOGIN", "nomor karyawan atau PIN salah");
        let employee_no = employee_no.trim();
        if employee_no.is_empty() || pin.trim().is_empty() {
            return Err(generic());
        }
        let Some(employee) = self.store().employee_by_no(employee_no)? else {
            return Err(generic());
        };
        if employee.status == EmploymentStatus::Exited {
            return Err(conflict(
                "E_PORTAL_LOGIN",
                "akun karyawan sudah tidak aktif",
            ));
        }
        let Some(mut credential) = self.store().portal_credential(employee.id)? else {
            return Err(generic());
        };
        if !credential.active {
            return Err(generic());
        }
        if credential.is_locked(now) {
            return Err(conflict(
                "E_PORTAL_LOCKED",
                "terlalu banyak percobaan gagal; coba lagi beberapa menit lagi",
            ));
        }
        let valid = verify_password(&credential.pin_hash, pin.trim()).unwrap_or(false);
        if !valid {
            credential.failed_attempts += 1;
            if credential.failed_attempts >= EmployeePortalCredential::MAX_FAILED_ATTEMPTS {
                credential.locked_until =
                    Some(now.plus_seconds(EmployeePortalCredential::LOCKOUT_MINUTES * 60));
                credential.failed_attempts = 0;
            }
            let _ = self
                .store_mut()
                .save_employee_portal_credential(&credential);
            return Err(generic());
        }
        credential.failed_attempts = 0;
        credential.locked_until = None;
        credential.last_login_at = Some(now);
        let actor = portal_actor();
        self.store_mut().transact(|tx| {
            tx.save_employee_portal_credential(&credential)?;
            tx.append_audit(
                &actor,
                "portal.login",
                "employee",
                &employee.id.to_string(),
                serde_json::json!({"employee_no": employee.employee_no}),
                now,
            )?;
            Ok(())
        })?;
        Ok(PortalEmployeeView {
            employee_id: employee.id,
            employee_no: employee.employee_no,
            full_name: employee.full_name,
            job_title: employee.job_title,
            org_unit: employee.org_unit,
        })
    }

    pub fn portal_punch(
        &mut self,
        employee_id: EmployeeId,
        kind: PunchKind,
        latitude: f64,
        longitude: f64,
        accuracy_m: Option<f64>,
    ) -> AppResult<PortalPunchResult> {
        let now = UtcInstant::now();
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            return Err(validation("E_PORTAL_GEO", "koordinat lokasi tidak valid"));
        }
        if let Some(accuracy) = accuracy_m
            && (!accuracy.is_finite() || accuracy < 0.0)
        {
            return Err(validation("E_PORTAL_GEO", "akurasi lokasi tidak valid"));
        }
        let employee = self.store().employee(employee_id)?;
        if employee.status == EmploymentStatus::Exited {
            return Err(conflict(
                "E_EMPLOYEE_EXITED",
                "akun karyawan sudah tidak aktif",
            ));
        }
        let config = self.read_portal_config()?;
        if config.locations.is_empty() {
            return Err(conflict(
                "E_PORTAL_GEOFENCE",
                "HR belum mengatur lokasi kantor untuk absensi",
            ));
        }
        let Some((location, distance)) = nearest_geofence(&config.locations, latitude, longitude)
        else {
            return Err(conflict(
                "E_PORTAL_GEOFENCE",
                "HR belum mengatur lokasi kantor untuk absensi",
            ));
        };
        if distance > f64::from(location.radius_m) {
            return Err(validation(
                "E_OUTSIDE_GEOFENCE",
                format!(
                    "Anda {:.0} m dari {} (radius {} m). Absensi hanya diizinkan di dalam area kantor.",
                    distance, location.name, location.radius_m
                ),
            ));
        }
        let work_date = now.business_date();
        let today = self
            .store()
            .portal_punches_for_employee(employee_id, work_date, work_date)?;
        if today
            .iter()
            .any(|punch| punch.kind == kind && punch.status == PunchStatus::Pending)
        {
            return Err(conflict(
                "E_PORTAL_PUNCH_PENDING",
                "absensi yang sama sedang menunggu persetujuan HR",
            ));
        }
        if today
            .iter()
            .any(|punch| punch.kind == kind && punch.status == PunchStatus::Approved)
        {
            return Err(conflict(
                "E_PORTAL_ALREADY_PUNCHED",
                if kind == PunchKind::In {
                    "Anda sudah check-in hari ini"
                } else {
                    "Anda sudah check-out hari ini"
                },
            ));
        }
        let punch = PortalPunch {
            id: PunchId::new(),
            employee_id,
            work_date,
            kind,
            at: now,
            minute: business_minute_of_day(now),
            latitude,
            longitude,
            accuracy_m,
            distance_m: distance,
            location_id: location.id.clone(),
            location_name: location.name.clone(),
            radius_m: location.radius_m,
            status: PunchStatus::Pending,
            review_note: None,
            reviewed_by: None,
            reviewed_at: None,
            created_at: now,
        };
        let actor = portal_actor();
        let punch_for_tx = punch.clone();
        let payload = serde_json::json!({
            "employee_id": employee_id.to_string(),
            "employee_no": employee.employee_no,
            "kind": punch.kind.as_str(),
            "date": work_date.to_string(),
            "location_name": punch.location_name,
            "distance_m": punch.distance_m.round(),
            "accuracy_m": punch.accuracy_m,
        });
        self.store_mut().transact(|tx| {
            tx.save_portal_punch(&punch_for_tx)?;
            tx.append_audit(
                &actor,
                "portal.punch_recorded",
                "portal_punch",
                &punch_for_tx.id.to_string(),
                payload,
                now,
            )?;
            Ok(())
        })?;
        Ok(PortalPunchResult {
            location_name: location.name.clone(),
            radius_m: location.radius_m,
            distance_m: distance,
            punch,
        })
    }

    pub fn portal_attendance(
        &self,
        employee_id: EmployeeId,
        days: u32,
    ) -> AppResult<Vec<PortalPunch>> {
        let today = BusinessDate::today();
        let from = today.add_days(-i64::from(days.clamp(1, 90)));
        Ok(self
            .store()
            .portal_punches_for_employee(employee_id, from, today)?)
    }

    pub fn portal_employee(&self, employee_id: EmployeeId) -> AppResult<PortalEmployeeView> {
        let employee = self.store().employee(employee_id)?;
        Ok(PortalEmployeeView {
            employee_id: employee.id,
            employee_no: employee.employee_no,
            full_name: employee.full_name,
            job_title: employee.job_title,
            org_unit: employee.org_unit,
        })
    }

    // ------------------------------------------------------------------
    // HR review queue
    // ------------------------------------------------------------------

    fn punch_view(&self, punch: PortalPunch) -> AppResult<PortalPunchView> {
        let employee = self.store().employee(punch.employee_id)?;
        Ok(PortalPunchView {
            punch,
            employee_no: employee.employee_no,
            employee_name: employee.full_name,
        })
    }

    pub fn list_portal_punches(
        &self,
        status: Option<String>,
        work_date: Option<BusinessDate>,
        limit: Option<u32>,
    ) -> AppResult<Vec<PortalPunchView>> {
        self.require_session_pub()?;
        let status = match status.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => Some(PunchStatus::parse(raw).ok_or_else(|| {
                validation(
                    "E_PUNCH_STATUS",
                    "status punch harus pending/approved/rejected",
                )
            })?),
        };
        let punches = self.store().list_portal_punches(
            status,
            work_date,
            limit.unwrap_or(200).clamp(1, 1000) as usize,
        )?;
        punches
            .into_iter()
            .map(|punch| self.punch_view(punch))
            .collect()
    }

    /// Approve a pending portal punch. When an approved In and an
    /// approved Out exist for the same employee and business date, the
    /// day's check-in is materialized (source `portal`) so attendance
    /// summaries and payroll see it. A conflicting manual/imported
    /// check-in is never overwritten silently.
    pub fn approve_portal_punch(
        &mut self,
        punch_id: PunchId,
        note: Option<String>,
    ) -> AppResult<PortalPunch> {
        let now = UtcInstant::now();
        let operator_id = self.require_active_pub()?.operator_id;
        let mut punch = self.store().portal_punch(punch_id)?;
        if punch.status != PunchStatus::Pending {
            return Err(conflict("E_PUNCH_DECIDED", "punch ini sudah diputuskan"));
        }
        let same_day = self.store().portal_punches_for_employee(
            punch.employee_id,
            punch.work_date,
            punch.work_date,
        )?;
        let opposite_approved = same_day.iter().find(|other| {
            other.id != punch.id
                && other.kind != punch.kind
                && other.status == PunchStatus::Approved
        });
        if let Some(other) = opposite_approved {
            let ordered = match punch.kind {
                PunchKind::Out => punch.minute > other.minute,
                PunchKind::In => other.minute > punch.minute,
            };
            if !ordered {
                return Err(conflict(
                    "E_PUNCH_ORDER",
                    "waktu check-out harus setelah check-in; tolak punch ini atau koreksi jadwal",
                ));
            }
        }
        let existing_checkin = self
            .store()
            .list_checkins(&punch.employee_id, punch.work_date, punch.work_date)?
            .into_iter()
            .find(|row| row.date == punch.work_date);
        let materialize = opposite_approved.is_some();
        if materialize
            && existing_checkin
                .as_ref()
                .is_some_and(|checkin| checkin.source != CheckinSource::Portal)
        {
            return Err(conflict(
                "E_CHECKIN_EXISTS",
                "sudah ada check-in manual/impor pada tanggal ini; hapus atau koreksi dulu sebelum menyetujui punch portal",
            ));
        }
        let employee = self.store().employee(punch.employee_id)?;
        punch.status = PunchStatus::Approved;
        punch.reviewed_by = Some(operator_id);
        punch.reviewed_at = Some(now);
        punch.review_note = note
            .filter(|value| !value.trim().is_empty())
            .map(|value| value.trim().to_owned());
        let in_minute = match punch.kind {
            PunchKind::In => punch.minute,
            PunchKind::Out => opposite_approved
                .map(|other| other.minute)
                .unwrap_or(punch.minute),
        };
        let out_minute = match punch.kind {
            PunchKind::Out => punch.minute,
            PunchKind::In => opposite_approved
                .map(|other| other.minute)
                .unwrap_or(punch.minute),
        };
        let materialized = if materialize {
            let mut checkin = Checkin::record(
                punch.employee_id,
                punch.work_date,
                in_minute,
                out_minute,
                CheckinSource::Portal,
                Some("approved attendance-portal punches".to_owned()),
                now,
            )?;
            if let Some(existing) = &existing_checkin {
                checkin.id = existing.id;
            }
            Some(checkin)
        } else {
            None
        };
        let actor = self.actor()?;
        let punch_for_tx = punch.clone();
        let checkin_for_tx = materialized.clone();
        let payload = serde_json::json!({
            "punch_id": punch.id.to_string(),
            "employee_id": punch.employee_id.to_string(),
            "employee_no": employee.employee_no,
            "kind": punch.kind.as_str(),
            "date": punch.work_date.to_string(),
            "materialized_checkin": materialized.is_some(),
        });
        self.store_mut().transact(|tx| {
            tx.save_portal_punch(&punch_for_tx)?;
            if let Some(checkin) = &checkin_for_tx {
                tx.save_checkin(checkin)?;
            }
            tx.append_audit(
                &actor,
                "portal.punch_approved",
                "portal_punch",
                &punch_for_tx.id.to_string(),
                payload,
                now,
            )?;
            Ok(())
        })?;
        self.notify_punch_decision(&employee, &punch, true);
        Ok(punch)
    }

    pub fn reject_portal_punch(
        &mut self,
        punch_id: PunchId,
        reason: &str,
    ) -> AppResult<PortalPunch> {
        let now = UtcInstant::now();
        let operator_id = self.require_active_pub()?.operator_id;
        if reason.trim().chars().count() < 5 {
            return Err(validation(
                "E_PUNCH_REASON",
                "penolakan absensi butuh alasan minimal 5 karakter",
            ));
        }
        let mut punch = self.store().portal_punch(punch_id)?;
        if punch.status != PunchStatus::Pending {
            return Err(conflict("E_PUNCH_DECIDED", "punch ini sudah diputuskan"));
        }
        let employee = self.store().employee(punch.employee_id)?;
        punch.status = PunchStatus::Rejected;
        punch.reviewed_by = Some(operator_id);
        punch.reviewed_at = Some(now);
        punch.review_note = Some(reason.trim().to_owned());
        let actor = self.actor()?;
        let punch_for_tx = punch.clone();
        let payload = serde_json::json!({
            "punch_id": punch.id.to_string(),
            "employee_id": punch.employee_id.to_string(),
            "employee_no": employee.employee_no,
            "kind": punch.kind.as_str(),
            "date": punch.work_date.to_string(),
            "reason": punch.review_note,
        });
        self.store_mut().transact(|tx| {
            tx.save_portal_punch(&punch_for_tx)?;
            tx.append_audit(
                &actor,
                "portal.punch_rejected",
                "portal_punch",
                &punch_for_tx.id.to_string(),
                payload,
                now,
            )?;
            Ok(())
        })?;
        self.notify_punch_decision(&employee, &punch, false);
        Ok(punch)
    }

    fn notify_punch_decision(
        &mut self,
        employee: &hragents_core::people::Employee,
        punch: &PortalPunch,
        approved: bool,
    ) {
        let to = employee.email.clone();
        let kind_label = match punch.kind {
            PunchKind::In => "check-in",
            PunchKind::Out => "check-out",
        };
        let subject = if approved {
            format!("Absensi {kind_label} Anda disetujui")
        } else {
            format!("Absensi {kind_label} Anda ditolak")
        };
        let body = if approved {
            format!(
                "Halo {}, absensi {kind_label} Anda pada {} pukul {:02}:{:02} di {} telah disetujui HR.",
                employee.full_name,
                punch.work_date,
                punch.minute / 60,
                punch.minute % 60,
                punch.location_name
            )
        } else {
            format!(
                "Halo {}, absensi {kind_label} Anda pada {} pukul {:02}:{:02} ditolak HR. Alasan: {}",
                employee.full_name,
                punch.work_date,
                punch.minute / 60,
                punch.minute % 60,
                punch.review_note.as_deref().unwrap_or("-")
            )
        };
        self.queue_automated_email("attendance.punch_decided", to, &subject, &body);
    }
}
