//! Employee complaints (pengaduan): portal-side filing/messages under the
//! employee's own identity, and the HR inbox with replies and status
//! transitions. Anonymous complaints never expose the employee identity
//! in HR views or audit payloads.

use super::{AppError, AppResult, AppService};
use hragents_core::audit::AuditActor;
use hragents_core::complaints::{
    Complaint, ComplaintAuthor, ComplaintCategory, ComplaintMessage, ComplaintStatus,
    validate_complaint_body, validate_complaint_message, validate_complaint_title,
};
use hragents_core::error::DomainError;
use hragents_core::ids::{ComplaintId, ComplaintMessageId, EmployeeId};
use hragents_core::people::EmploymentStatus;
use hragents_core::time::UtcInstant;
use serde::{Deserialize, Serialize};

fn portal_actor() -> AuditActor {
    AuditActor::system("employee_portal")
}

fn validation(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::validation(code, message))
}

fn conflict(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::conflict(code, message))
}

/// HR-facing complaint row. Anonymous complaints mask the employee.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComplaintView {
    pub id: ComplaintId,
    pub anonymous: bool,
    pub category: ComplaintCategory,
    pub title: String,
    pub body: String,
    pub status: ComplaintStatus,
    pub created_at: UtcInstant,
    pub updated_at: UtcInstant,
    pub employee_name: String,
    pub employee_no: Option<String>,
    pub message_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComplaintDetailView {
    pub complaint: ComplaintView,
    pub messages: Vec<ComplaintMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComplaintReplyInput {
    pub complaint_id: ComplaintId,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
}

impl AppService {
    fn complaint_view(
        &self,
        complaint: Complaint,
        message_count: usize,
        employee: Option<&(String, String)>,
    ) -> AppResult<ComplaintView> {
        let (employee_name, employee_no) = if complaint.anonymous {
            ("Anonim".to_owned(), None)
        } else {
            match employee {
                Some((employee_no, full_name)) => (full_name.clone(), Some(employee_no.clone())),
                None => ("Karyawan tidak ditemukan".to_owned(), None),
            }
        };
        Ok(ComplaintView {
            id: complaint.id,
            anonymous: complaint.anonymous,
            category: complaint.category,
            title: complaint.title,
            body: complaint.body,
            status: complaint.status,
            created_at: complaint.created_at,
            updated_at: complaint.updated_at,
            employee_name,
            employee_no,
            message_count,
        })
    }

    /// Batch view projection: one grouped count query + one chunked
    /// employee lookup for the whole list (no per-row queries).
    fn complaint_views(&self, complaints: Vec<Complaint>) -> AppResult<Vec<ComplaintView>> {
        let counts = self.store().complaint_message_counts()?;
        let ids: Vec<EmployeeId> = complaints.iter().map(|item| item.employee_id).collect();
        let employees = self.store().employee_no_names_for_ids(&ids)?;
        complaints
            .into_iter()
            .map(|complaint| {
                let count = counts.get(&complaint.id).copied().unwrap_or(0);
                let employee_id = complaint.employee_id;
                self.complaint_view(complaint, count, employees.get(&employee_id))
            })
            .collect()
    }

    // ------------------------------------------------------------------
    // Portal-facing (employee-authenticated by portal token)
    // ------------------------------------------------------------------

    pub fn portal_create_complaint(
        &mut self,
        employee_id: EmployeeId,
        category: ComplaintCategory,
        title: &str,
        body: &str,
        anonymous: bool,
    ) -> AppResult<Complaint> {
        let now = UtcInstant::now();
        let employee = self.store().employee(employee_id)?;
        if employee.status == EmploymentStatus::Exited {
            return Err(conflict(
                "E_EMPLOYEE_EXITED",
                "akun karyawan sudah tidak aktif",
            ));
        }
        let title = validate_complaint_title(title)?;
        let body = validate_complaint_body(body)?;
        let complaint = Complaint {
            id: ComplaintId::new(),
            employee_id,
            anonymous,
            category,
            title,
            body,
            status: ComplaintStatus::Open,
            created_at: now,
            updated_at: now,
        };
        let actor = portal_actor();
        let complaint_for_tx = complaint.clone();
        let payload = serde_json::json!({
            "category": category.as_str(),
            "anonymous": anonymous,
        });
        self.store_mut().transact(|tx| {
            tx.save_complaint(&complaint_for_tx)?;
            tx.append_audit(
                &actor,
                "complaint.created",
                "complaint",
                &complaint_for_tx.id.to_string(),
                payload,
                now,
            )?;
            Ok(())
        })?;
        Ok(complaint)
    }

    pub fn portal_list_complaints(&self, employee_id: EmployeeId) -> AppResult<Vec<Complaint>> {
        Ok(self.store().list_complaints(None, Some(employee_id), 500)?)
    }

    /// Direct owned lookup so complaint detail works even when the
    /// employee has more complaints than the portal list limit.
    pub fn portal_owned_complaint(
        &self,
        employee_id: EmployeeId,
        complaint_id: ComplaintId,
    ) -> AppResult<Complaint> {
        let complaint = self.store().complaint(complaint_id)?;
        if complaint.employee_id != employee_id {
            return Err(AppError::Domain(DomainError::NotFound {
                entity: "complaint",
                id: complaint_id.to_string(),
            }));
        }
        Ok(complaint)
    }

    pub fn portal_complaint_messages(
        &self,
        employee_id: EmployeeId,
        complaint_id: ComplaintId,
    ) -> AppResult<Vec<ComplaintMessage>> {
        let _ = self.portal_owned_complaint(employee_id, complaint_id)?;
        Ok(self.store().list_complaint_messages(complaint_id)?)
    }

    pub fn portal_add_complaint_message(
        &mut self,
        employee_id: EmployeeId,
        complaint_id: ComplaintId,
        body: &str,
    ) -> AppResult<ComplaintMessage> {
        let now = UtcInstant::now();
        let mut complaint = self.store().complaint(complaint_id)?;
        if complaint.employee_id != employee_id {
            return Err(AppError::Domain(DomainError::NotFound {
                entity: "complaint",
                id: complaint_id.to_string(),
            }));
        }
        if complaint.status.is_closed() {
            return Err(conflict(
                "E_COMPLAINT_CLOSED",
                "pengaduan ini sudah ditutup; buat pengaduan baru bila perlu",
            ));
        }
        let body = validate_complaint_message(body)?;
        let message = ComplaintMessage {
            id: ComplaintMessageId::new(),
            complaint_id,
            author: ComplaintAuthor::Employee,
            operator_id: None,
            body,
            created_at: now,
        };
        complaint.updated_at = now;
        let actor = portal_actor();
        let message_for_tx = message.clone();
        let complaint_for_tx = complaint.clone();
        self.store_mut().transact(|tx| {
            tx.save_complaint(&complaint_for_tx)?;
            tx.save_complaint_message(&message_for_tx)?;
            tx.append_audit(
                &actor,
                "complaint.employee_replied",
                "complaint",
                &complaint_id.to_string(),
                serde_json::json!({"message_id": message_for_tx.id.to_string()}),
                now,
            )?;
            Ok(())
        })?;
        Ok(message)
    }

    // ------------------------------------------------------------------
    // HR inbox
    // ------------------------------------------------------------------

    pub fn list_complaints(&self, status: Option<String>) -> AppResult<Vec<ComplaintView>> {
        self.require_session_pub()?;
        let status = match status.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => Some(ComplaintStatus::parse(raw).ok_or_else(|| {
                validation(
                    "E_COMPLAINT_STATUS",
                    "status pengaduan harus open/in_review/resolved/rejected",
                )
            })?),
        };
        let rows = self.store().list_complaints(status, None, 500)?;
        self.complaint_views(rows)
    }

    pub fn complaint_detail(&self, complaint_id: ComplaintId) -> AppResult<ComplaintDetailView> {
        self.require_session_pub()?;
        let complaint = self.store().complaint(complaint_id)?;
        let messages = self.store().list_complaint_messages(complaint_id)?;
        let count = messages.len();
        let employees = self
            .store()
            .employee_no_names_for_ids(&[complaint.employee_id])?;
        let employee_id = complaint.employee_id;
        let view = self.complaint_view(complaint, count, employees.get(&employee_id))?;
        Ok(ComplaintDetailView {
            complaint: view,
            messages,
        })
    }

    /// HR replies and/or moves the status. Replied-to open complaints move
    /// to `in_review` automatically; closing requires an explicit status.
    pub fn reply_complaint(
        &mut self,
        input: ComplaintReplyInput,
    ) -> AppResult<ComplaintDetailView> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let operator_id = self.require_active_pub()?.operator_id;
        let mut complaint = self.store().complaint(input.complaint_id)?;
        if complaint.status.is_closed() {
            return Err(conflict(
                "E_COMPLAINT_CLOSED",
                "pengaduan ini sudah ditutup",
            ));
        }
        let reply_body = match input.body.as_deref().map(str::trim) {
            Some(value) if !value.is_empty() => Some(validate_complaint_message(value)?),
            _ => None,
        };
        let new_status = match input.status.as_deref().map(str::trim) {
            Some(raw) if !raw.is_empty() => Some(ComplaintStatus::parse(raw).ok_or_else(|| {
                validation(
                    "E_COMPLAINT_STATUS",
                    "status pengaduan harus open/in_review/resolved/rejected",
                )
            })?),
            _ => None,
        };
        if reply_body.is_none() && new_status.is_none() {
            return Err(validation(
                "E_COMPLAINT_EMPTY",
                "tulis balasan atau ubah status pengaduan",
            ));
        }
        let mut message = None;
        if let Some(body) = reply_body {
            message = Some(ComplaintMessage {
                id: ComplaintMessageId::new(),
                complaint_id: complaint.id,
                author: ComplaintAuthor::Hr,
                operator_id: Some(operator_id),
                body,
                created_at: now,
            });
        }
        if let Some(status) = new_status {
            if status == ComplaintStatus::Open && complaint.status != ComplaintStatus::Open {
                return Err(validation(
                    "E_COMPLAINT_STATUS",
                    "pengaduan yang sudah ditinjau tidak dapat dikembalikan ke terbuka",
                ));
            }
            complaint.status = status;
        } else if complaint.status == ComplaintStatus::Open {
            complaint.status = ComplaintStatus::InReview;
        }
        complaint.updated_at = now;
        let actor = self.actor()?;
        let complaint_for_tx = complaint.clone();
        let message_for_tx = message.clone();
        let payload = serde_json::json!({
            "status": complaint.status.as_str(),
            "replied": message.is_some(),
        });
        self.store_mut().transact(|tx| {
            tx.save_complaint(&complaint_for_tx)?;
            if let Some(item) = &message_for_tx {
                tx.save_complaint_message(item)?;
            }
            tx.append_audit(
                &actor,
                "complaint.hr_replied",
                "complaint",
                &complaint.id.to_string(),
                payload,
                now,
            )?;
            Ok(())
        })?;
        // Automated email: only non-anonymous complaints whose employee
        // has an email address; never discloses anonymous ones.
        if !complaint.anonymous
            && let Ok(employee) = self.store().employee(complaint.employee_id)
        {
            let to = employee.email.clone();
            let status_text = match complaint.status {
                ComplaintStatus::Open => "terbuka",
                ComplaintStatus::InReview => "dalam peninjauan",
                ComplaintStatus::Resolved => "selesai",
                ComplaintStatus::Rejected => "ditolak",
            };
            let body_text = match &message {
                Some(item) => format!(
                    "Halo {}, HR telah membalas pengaduan \"{}\": {}\n\nStatus: {}.",
                    employee.full_name, complaint.title, item.body, status_text
                ),
                None => format!(
                    "Halo {}, status pengaduan \"{}\" kini {}. HR akan menghubungi Anda bila diperlukan.",
                    employee.full_name, complaint.title, status_text
                ),
            };
            self.queue_automated_email(
                "complaint.reply",
                to,
                &format!("Tanggapan pengaduan: {}", complaint.title),
                &body_text,
            );
        }
        self.complaint_detail(complaint.id)
    }
}
