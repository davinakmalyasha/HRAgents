//! Persistence + service wiring for the candidate async asynchronous
//! interview (the pure state machine lives in `candidate_interview.rs`).
//!
//! HR creates a Draft with approved questions, approves it (named human),
//! then sends it: a one-time raw token is generated here (32 random bytes)
//! and only its SHA-256 hex is stored. The candidate opens the portal page
//! and answers through bearer-token endpoints; no scoring exists — answers
//! are evidence for a named human reviewer, and `mark_reviewed` records
//! only who/when.

use super::{AppError, AppResult, AppService};
use crate::candidate_interview::{
    ApprovedQuestion, CandidateInterviewAnswer, CandidateInterviewError, CandidateInterviewSession,
    CandidateInterviewState, EVIDENCE_ONLY_NOTICE,
};
use hragents_core::audit::hex_sha256;
use hragents_core::error::DomainError;
use hragents_core::ids::ApplicationId;
use hragents_core::time::UtcInstant;
use hragents_store::CandidateInterviewRecord;
use serde::{Deserialize, Serialize};

const DEFAULT_VALID_HOURS: u32 = 168;
const MAX_VALID_HOURS: u32 = 336;

fn validation(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::validation(code, message))
}

fn conflict(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Domain(DomainError::conflict(code, message))
}

fn map_machine_error(error: CandidateInterviewError) -> AppError {
    use CandidateInterviewError as E;
    match error {
        E::Expired { .. } => conflict("E_INTERVIEW_EXPIRED", error.to_string()),
        E::WrongState { .. } | E::DuplicateAnswer { .. } | E::IncompleteSubmission { .. } => {
            conflict("E_CANDIDATE_INTERVIEW", error.to_string())
        }
        E::InvalidTokenHash => validation("E_CANDIDATE_INTERVIEW", error.to_string()),
        _ => validation("E_CANDIDATE_INTERVIEW", error.to_string()),
    }
}

fn now_secs() -> i64 {
    UtcInstant::now().millis() / 1000
}

/// Question shape for HR input and persistence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateQuestionInput {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub rubric_hint: String,
}

impl From<CandidateQuestionInput> for ApprovedQuestion {
    fn from(input: CandidateQuestionInput) -> Self {
        Self {
            id: input.id.trim().to_owned(),
            text: input.text.trim().to_owned(),
            rubric_hint: input.rubric_hint.trim().to_owned(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateInterviewInput {
    pub application_id: ApplicationId,
    pub questions: Vec<CandidateQuestionInput>,
    /// Validity window in hours from creation (default 168 = 7 days).
    #[serde(default)]
    pub valid_for_hours: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateInterviewAnswerView {
    pub question_id: String,
    pub text: String,
}

/// HR-facing view. Candidate portal projections never use this shape (it
/// carries `rubric_hint`, operator ids, and answers).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateInterviewView {
    pub id: String,
    pub application_id: String,
    pub state: String,
    pub questions: Vec<CandidateQuestionInput>,
    pub consent_notice_version: String,
    pub approved_by: String,
    pub reviewed_by: String,
    pub sent_at: Option<i64>,
    pub opened_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub submitted_at: Option<i64>,
    pub reviewed_at: Option<i64>,
    pub answers: Vec<CandidateInterviewAnswerView>,
    pub expired: bool,
}

/// Result of sending an invitation: the raw token is returned exactly
/// once (never persisted or logged) for HR to share through the channel
/// of their choice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateInterviewInviteView {
    pub session: CandidateInterviewView,
    pub invite_token: String,
    pub invite_path: String,
}

fn session_from_record(record: &CandidateInterviewRecord) -> AppResult<CandidateInterviewSession> {
    let questions_input: Vec<CandidateQuestionInput> = serde_json::from_str(&record.questions_json)
        .map_err(|error| {
            AppError::Domain(DomainError::invariant(format!(
                "stored candidate interview questions: {error}"
            )))
        })?;
    let questions: Vec<ApprovedQuestion> = questions_input.into_iter().map(Into::into).collect();
    let hash = if record.token_hash_hex.is_empty() {
        // Drafts created before a token exists carry no hash yet.
        "0".repeat(64)
    } else {
        record.token_hash_hex.clone()
    };
    let mut session = CandidateInterviewSession::new(
        &record.id,
        &record.application_id,
        &hash,
        questions,
        &record.consent_notice_version,
        if record.expires_at > 0 {
            Some(record.expires_at)
        } else {
            None
        },
    )
    .map_err(map_machine_error)?;
    session.state = match record.state.as_str() {
        "draft" => CandidateInterviewState::Draft,
        "sent" => CandidateInterviewState::Sent,
        "opened" => CandidateInterviewState::Opened,
        "in_progress" => CandidateInterviewState::InProgress,
        "submitted" => CandidateInterviewState::Submitted,
        "reviewed" => CandidateInterviewState::Reviewed,
        other => {
            return Err(AppError::Domain(DomainError::invariant(format!(
                "unknown candidate interview state '{other}'"
            ))));
        }
    };
    session.sent_at = record.sent_at;
    session.opened_at = record.opened_at;
    session.submitted_at = record.submitted_at;
    session.reviewed_at = record.reviewed_at;
    session.approved_by = record.approved_by.clone();
    session.reviewed_by = record.reviewed_by.clone();
    // Order answers by the question order (store loads by question id).
    session.answers = session
        .questions
        .iter()
        .filter_map(|question| {
            record
                .answers
                .iter()
                .find(|(question_id, ..)| *question_id == question.id)
                .map(|(question_id, text, ..)| CandidateInterviewAnswer {
                    question_id: question_id.clone(),
                    text: text.clone(),
                })
        })
        .collect();
    Ok(session)
}

fn record_from_session(
    session: &CandidateInterviewSession,
    candidate_id: Option<&str>,
    created_by: &str,
    created_at: i64,
) -> AppResult<CandidateInterviewRecord> {
    let questions: Vec<CandidateQuestionInput> = session
        .questions
        .iter()
        .map(|question| CandidateQuestionInput {
            id: question.id.clone(),
            text: question.text.clone(),
            rubric_hint: question.rubric_hint.clone(),
        })
        .collect();
    let questions_json =
        serde_json::to_string(&questions).map_err(|error| AppError::Export(error.to_string()))?;
    let now = now_secs();
    let answers = session
        .answers
        .iter()
        .map(|answer| (answer.question_id.clone(), answer.text.clone(), now, now))
        .collect();
    Ok(CandidateInterviewRecord {
        id: session.id.clone(),
        application_id: session.application_id.clone(),
        candidate_id: candidate_id.map(ToOwned::to_owned),
        token_hash_hex: if session.state == CandidateInterviewState::Draft {
            // Drafts never carry a real token hash; the placeholder is
            // replaced atomically when the invitation is sent.
            String::new()
        } else {
            session.token_hash_hex.clone()
        },
        questions_json,
        state: session.state.as_str().to_owned(),
        consent_notice_version: session.consent_notice_version.clone(),
        approved_by: session.approved_by.clone(),
        reviewed_by: session.reviewed_by.clone(),
        sent_at: session.sent_at,
        opened_at: session.opened_at,
        expires_at: session.expires_at.unwrap_or(0),
        submitted_at: session.submitted_at,
        reviewed_at: session.reviewed_at,
        created_by: created_by.to_owned(),
        created_at,
        updated_at: UtcInstant::now().millis(),
        answers,
    })
}

fn view_from_session(session: &CandidateInterviewSession, now: i64) -> CandidateInterviewView {
    CandidateInterviewView {
        id: session.id.clone(),
        application_id: session.application_id.clone(),
        state: session.state.as_str().to_owned(),
        questions: session
            .questions
            .iter()
            .map(|question| CandidateQuestionInput {
                id: question.id.clone(),
                text: question.text.clone(),
                rubric_hint: question.rubric_hint.clone(),
            })
            .collect(),
        consent_notice_version: session.consent_notice_version.clone(),
        approved_by: session.approved_by.clone(),
        reviewed_by: session.reviewed_by.clone(),
        sent_at: session.sent_at,
        opened_at: session.opened_at,
        expires_at: session.expires_at,
        submitted_at: session.submitted_at,
        reviewed_at: session.reviewed_at,
        answers: session
            .answers
            .iter()
            .map(|answer| CandidateInterviewAnswerView {
                question_id: answer.question_id.clone(),
                text: answer.text.clone(),
            })
            .collect(),
        expired: session.is_expired(now),
    }
}

/// Candidate-facing portal projection: never includes rubric hints,
/// operator ids, or token material.
fn portal_projection(
    session: &CandidateInterviewSession,
    now: i64,
) -> AppResult<serde_json::Value> {
    let expires_at = session.expires_at;
    Ok(serde_json::json!({
        "state": session.state.as_str(),
        "consent_notice_version": session.consent_notice_version,
        "evidence_notice": EVIDENCE_ONLY_NOTICE,
        "expires_at": expires_at,
        "expired": session.is_expired(now),
        "questions": session.questions.iter().map(|question| serde_json::json!({
            "id": question.id,
            "text": question.text,
        })).collect::<Vec<_>>(),
        "answers": session.answers.iter().map(|answer| serde_json::json!({
            "question_id": answer.question_id,
            "text": answer.text,
        })).collect::<Vec<_>>(),
    }))
}

impl AppService {
    fn load_interview(
        &self,
        id: &str,
    ) -> AppResult<(CandidateInterviewSession, CandidateInterviewRecord)> {
        let record = self
            .store()
            .candidate_interview_record(id)?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "candidate_interview",
                    id: id.to_owned(),
                })
            })?;
        let session = session_from_record(&record)?;
        Ok((session, record))
    }

    fn save_interview(
        &mut self,
        session: &CandidateInterviewSession,
        record: &CandidateInterviewRecord,
    ) -> AppResult<()> {
        let saved = record_from_session(
            session,
            record.candidate_id.as_deref(),
            &record.created_by,
            record.created_at,
        )?;
        self.store_mut().save_candidate_interview_record(&saved)?;
        Ok(())
    }

    pub fn create_candidate_interview(
        &mut self,
        input: CandidateInterviewInput,
    ) -> AppResult<CandidateInterviewView> {
        self.require_hr_active_pub()?;
        self.require_active()?;
        let now = now_secs();
        let application = self.store().application(input.application_id)?;
        if application.stage.is_terminal() {
            return Err(conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed",
            ));
        }
        let candidate = self.store().candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; the candidate interview is blocked",
            ));
        }
        let questions: Vec<ApprovedQuestion> =
            input.questions.into_iter().map(Into::into).collect();
        let hours = input.valid_for_hours.unwrap_or(DEFAULT_VALID_HOURS);
        if hours == 0 || hours > MAX_VALID_HOURS {
            return Err(validation(
                "E_CANDIDATE_INTERVIEW",
                format!("valid_for_hours must be within 1..={MAX_VALID_HOURS}"),
            ));
        }
        let mut id_bytes = [0u8; 16];
        getrandom::fill(&mut id_bytes).map_err(|error| {
            AppError::Domain(DomainError::invariant(format!(
                "os randomness unavailable: {error}"
            )))
        })?;
        let session_id: String = id_bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let session = CandidateInterviewSession::new(
            &session_id,
            &application.id.to_string(),
            &"0".repeat(64),
            questions,
            "ai-evidence-v1",
            Some(now + i64::from(hours) * 3600),
        )
        .map_err(map_machine_error)?;
        let actor = self.actor()?;
        let created_by = actor.actor_id.clone();
        let record = record_from_session(
            &session,
            Some(&candidate.id.to_string()),
            &created_by,
            UtcInstant::now().millis(),
        )?;
        self.store_mut().save_candidate_interview_record(&record)?;
        self.append_audit_pub(
            "candidate_interview.created",
            "candidate_interview",
            &session.id,
            serde_json::json!({
                "application_id": application.id.to_string(),
                "question_count": session.questions.len(),
                "consent_notice_version": session.consent_notice_version,
            }),
            UtcInstant::now(),
        )?;
        Ok(view_from_session(&session, now))
    }

    /// Record the named human approver for a draft interview (fresh
    /// re-auth, HR seat). Sending requires this approval.
    pub fn approve_candidate_interview(
        &mut self,
        session_id: &str,
    ) -> AppResult<CandidateInterviewView> {
        let operator_id = self.require_hr_reauth_pub()?.operator_id.to_string();
        self.require_active()?;
        let (mut session, record) = self.load_interview(session_id)?;
        session.approve(&operator_id).map_err(map_machine_error)?;
        self.save_interview(&session, &record)?;
        self.append_audit_pub(
            "candidate_interview.approved",
            "candidate_interview",
            session_id,
            serde_json::json!({"approved_by": operator_id}),
            UtcInstant::now(),
        )?;
        Ok(view_from_session(&session, now_secs()))
    }

    /// Generate a one-time bearer token (raw token returned once, only
    /// its SHA-256 hex persisted) and move Draft → Sent. Consent is
    /// re-checked at send time.
    pub fn send_candidate_interview(
        &mut self,
        session_id: &str,
    ) -> AppResult<CandidateInterviewInviteView> {
        self.require_hr_active_pub()?;
        self.require_active()?;
        let now = now_secs();
        let (mut session, record) = self.load_interview(session_id)?;
        if session.state != CandidateInterviewState::Draft {
            return Err(conflict(
                "E_CANDIDATE_INTERVIEW",
                "only a draft candidate interview can be sent",
            ));
        }
        let mut token_bytes = [0u8; 32];
        getrandom::fill(&mut token_bytes).map_err(|error| {
            AppError::Domain(DomainError::invariant(format!(
                "os randomness unavailable: {error}"
            )))
        })?;
        let raw_token: String = token_bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        session.token_hash_hex = hex_sha256(raw_token.as_bytes());
        session.send(now).map_err(map_machine_error)?;
        self.save_interview(&session, &record)?;
        self.append_audit_pub(
            "candidate_interview.sent",
            "candidate_interview",
            session_id,
            serde_json::json!({
                "application_id": session.application_id,
                "expires_at": session.expires_at,
                "question_count": session.questions.len(),
            }),
            UtcInstant::now(),
        )?;
        Ok(CandidateInterviewInviteView {
            session: view_from_session(&session, now),
            invite_path: format!("/candidate-interview?token={raw_token}"),
            invite_token: raw_token,
        })
    }

    pub fn list_candidate_interviews(
        &self,
        application_id: Option<&str>,
    ) -> AppResult<Vec<CandidateInterviewView>> {
        self.require_session_pub()?;
        let now = now_secs();
        let records = self.store().list_candidate_interviews(application_id)?;
        let mut views = Vec::with_capacity(records.len());
        for record in records {
            let session = session_from_record(&record)?;
            views.push(view_from_session(&session, now));
        }
        Ok(views)
    }

    /// Record that a named human has reviewed submitted answers. Records
    /// who/when only; the actual judgement stays in the human workflow.
    pub fn mark_candidate_interview_reviewed(
        &mut self,
        session_id: &str,
    ) -> AppResult<CandidateInterviewView> {
        let operator_id = self.require_hr_active_pub()?.operator_id.to_string();
        self.require_active()?;
        let now = now_secs();
        let (mut session, record) = self.load_interview(session_id)?;
        session
            .mark_reviewed(&operator_id, now)
            .map_err(map_machine_error)?;
        self.save_interview(&session, &record)?;
        self.append_audit_pub(
            "candidate_interview.reviewed",
            "candidate_interview",
            session_id,
            serde_json::json!({"reviewed_by": operator_id}),
            UtcInstant::now(),
        )?;
        Ok(view_from_session(&session, now))
    }

    // -----------------------------------------------------------------
    // Candidate portal bearer-token operations
    // -----------------------------------------------------------------

    fn interview_for_token(&self, token: &str) -> AppResult<CandidateInterviewSession> {
        let token = token.trim();
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid_token());
        }
        let hash = hex_sha256(token.as_bytes());
        let record = self
            .store()
            .candidate_interview_by_token_hash(&hash)?
            .ok_or_else(invalid_token)?;
        let session = session_from_record(&record)?;
        if !session.verify_token_with(token, |presented| hex_sha256(presented.as_bytes())) {
            return Err(invalid_token());
        }
        Ok(session)
    }

    pub fn portal_candidate_interview(&self, token: &str) -> AppResult<serde_json::Value> {
        let session = self.interview_for_token(token)?;
        let now = now_secs();
        if session.is_expired(now) {
            return Err(conflict(
                "E_INTERVIEW_EXPIRED",
                "tautan wawancara sudah kedaluwarsa; hubungi HR untuk tautan baru",
            ));
        }
        portal_projection(&session, now)
    }

    fn persist_portal_session(
        &mut self,
        session: &CandidateInterviewSession,
        action: &str,
    ) -> AppResult<()> {
        let record = self
            .store()
            .candidate_interview_record(&session.id)?
            .ok_or_else(invalid_token)?;
        self.save_interview(session, &record)?;
        self.append_audit_pub(
            action,
            "candidate_interview",
            &session.id,
            serde_json::json!({
                "application_id": session.application_id,
                "state": session.state.as_str(),
                "by": "candidate_portal",
            }),
            UtcInstant::now(),
        )?;
        Ok(())
    }

    pub fn portal_candidate_interview_open(&mut self, token: &str) -> AppResult<serde_json::Value> {
        let mut session = self.interview_for_token(token)?;
        let now = now_secs();
        session.mark_opened(now).map_err(map_machine_error)?;
        self.persist_portal_session(&session, "candidate_interview.opened")?;
        portal_projection(&session, now)
    }

    pub fn portal_candidate_interview_begin(
        &mut self,
        token: &str,
    ) -> AppResult<serde_json::Value> {
        let mut session = self.interview_for_token(token)?;
        let now = now_secs();
        if session.is_expired(now) {
            return Err(conflict(
                "E_INTERVIEW_EXPIRED",
                "tautan wawancara sudah kedaluwarsa; hubungi HR untuk tautan baru",
            ));
        }
        session.begin_answering().map_err(map_machine_error)?;
        self.persist_portal_session(&session, "candidate_interview.started")?;
        portal_projection(&session, now)
    }

    pub fn portal_candidate_interview_answer(
        &mut self,
        token: &str,
        question_id: &str,
        text: &str,
    ) -> AppResult<serde_json::Value> {
        let mut session = self.interview_for_token(token)?;
        let now = now_secs();
        session
            .submit_answer(question_id, text, now)
            .map_err(map_machine_error)?;
        self.persist_portal_session(&session, "candidate_interview.answered")?;
        portal_projection(&session, now)
    }

    pub fn portal_candidate_interview_submit(
        &mut self,
        token: &str,
    ) -> AppResult<serde_json::Value> {
        let mut session = self.interview_for_token(token)?;
        let now = now_secs();
        session.submit(now).map_err(map_machine_error)?;
        self.persist_portal_session(&session, "candidate_interview.submitted")?;
        portal_projection(&session, now)
    }
}

fn invalid_token() -> AppError {
    AppError::Domain(DomainError::validation(
        "E_INTERVIEW_TOKEN",
        "tautan wawancara tidak valid",
    ))
}
