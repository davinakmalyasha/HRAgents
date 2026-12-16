//! Candidate-facing async AI-assisted interviewer — pure state machine.
//!
//! Product law (non-negotiable): agents extract/communicate ONLY;
//! deterministic code stores state; a named HUMAN rates and decides. There is
//! NO scoring by the model, NO auto-rejection, and NO pass/fail output
//! anywhere in these types — `EvidenceSpan` has no score/verdict fields by
//! construction, and `EvidenceOnlyReport` cannot carry one.
//!
//! This module is std-only on purpose: String ids and `i64` unix-seconds
//! times, no `hragents-core`, no external crates, no serde. It compiles
//! standalone (`rustc --edition 2024 --test`) so the state rules can be
//! verified without the workspace. The main agent wires it in later.
//!
//! # Intended integration (for the main agent)
//!
//! Persistence proposal — schema v31 table sketch (current tree is v29;
//! sequence v31 after any v30 slice). Mirrors the `guide_json` precedent by
//! storing JSON blobs, plus a normalised answers child table so the
//! one-answer-per-question rule is also enforced by a PRIMARY KEY:
//!
//! ```sql
//! CREATE TABLE candidate_interview_sessions (
//!   id TEXT PRIMARY KEY,
//!   application_id TEXT NOT NULL REFERENCES applications(id),
//!   token_hash_hex TEXT NOT NULL,  -- SHA-256 hex of the raw bearer token,
//!                                  -- computed by the ipc layer OUTSIDE this
//!                                  -- module; the raw token is never stored
//!   state TEXT NOT NULL CHECK (state IN
//!     ('draft','sent','opened','in_progress','submitted','reviewed')),
//!   questions_json TEXT NOT NULL DEFAULT '[]',  -- ApprovedQuestion[]
//!   consent_notice_version TEXT NOT NULL DEFAULT '',
//!   approved_by TEXT NOT NULL DEFAULT '',       -- named human approver
//!   reviewed_by TEXT NOT NULL DEFAULT '',       -- named human reviewer
//!   sent_at INTEGER, opened_at INTEGER, expires_at INTEGER,
//!   submitted_at INTEGER, reviewed_at INTEGER,
//!   created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
//! );
//! CREATE INDEX idx_candidate_interview_token
//!   ON candidate_interview_sessions(token_hash_hex);
//! CREATE INDEX idx_candidate_interview_application
//!   ON candidate_interview_sessions(application_id);
//! CREATE TABLE candidate_interview_answers (
//!   session_id TEXT NOT NULL REFERENCES candidate_interview_sessions(id),
//!   question_id TEXT NOT NULL,
//!   answer_text TEXT NOT NULL,
//!   PRIMARY KEY (session_id, question_id)  -- exactly one answer per question
//! );
//! ```
//!
//! Portal HTTPS endpoint shape (reuse the rustls portal server in
//! `portal.rs`; these routes must be dispatched BEFORE the employee-session
//! check, because the candidate authenticates with the invitation bearer
//! token, not an employee PIN session):
//!
//! - `GET /api/candidate-interview` — `Authorization: Bearer <raw-token>`;
//!   ipc computes `hash_token_hex(raw)`, looks the session up by hash, and
//!   compares with `constant_time_token_hash_eq`. Returns a projection ONLY:
//!   `{session_id, consent_notice_version, notice_text, expires_at, state,
//!   questions:[{id, text}]}`. Never project `rubric_hint` (HR-internal),
//!   `token_hash_hex`, `approved_by`, or `reviewed_by` to the candidate.
//! - `POST /api/candidate-interview/open` — `mark_opened(now)` (handler may
//!   treat already-Opened/InProgress as success; the module stays strict).
//! - `POST /api/candidate-interview/begin` — `begin_answering()`.
//! - `POST /api/candidate-interview/answers` —
//!   `{answers:[{question_id, text}]}` → `submit_answers(...)` atomically.
//!   The page calls GET → open → begin → render, then POSTs once on submit.
//! - Error mapping: bad/missing token → 401 (generic message, no oracle);
//!   `Expired` → 410; `WrongState` → 409; validation → 422.
//!
//! Consent notice requirement: before `send`, ipc must have recorded the
//! candidate's consent for AI processing (cf. `interview_ai_processing` in
//! `interview_services.rs`) and frozen `consent_notice_version`. The portal
//! page must display the matching notice text BEFORE the candidate answers,
//! telling them that an AI assistant may extract/summarise evidence from
//! their answers, that no AI score or verdict is produced, and that a named
//! human reviews the answers and decides.
//!
//! Expiry / single-submit semantics: `expires_at` is an inclusive boundary —
//! mutations are valid while `now <= expires_at` and rejected with `Expired`
//! when `now > expires_at`. There is deliberately no `Expired` state in the
//! enum: an expired Sent/Opened/InProgress session simply rejects further
//! transitions (the handler surfaces `is_expired(now)` as HTTP 410) and HR
//! issues a fresh session. Submission is irreversible: once Submitted (or
//! Reviewed) every answer mutation is rejected; there is no reopen/edit path
//! in this slice.
//!
//! Token hashing contract: std has no SHA-256 and this module does not fake
//! one. The ipc layer computes SHA-256 hex outside (e.g.
//! `hragents_core::audit::hex_sha256`) and supplies it as the
//! `hash_token_hex` parameter / stored `token_hash_hex`. The raw token is
//! generated by ipc (32 random bytes), shown/sent to the candidate exactly
//! once over HTTPS, and never logged or stored.

use std::fmt;

/// Maximum characters (Unicode scalar values) in one trimmed answer.
pub const MAX_ANSWER_CHARS: usize = 4000;
/// Maximum total characters across all trimmed answers in a session.
pub const MAX_TOTAL_ANSWER_CHARS: usize = 20_000;
/// Maximum characters in one evidence quote (trimmed).
pub const MAX_EVIDENCE_QUOTE_CHARS: usize = 500;
/// Maximum characters in one evidence rationale (trimmed).
pub const MAX_EVIDENCE_RATIONALE_CHARS: usize = 1000;
/// Maximum evidence spans accepted per answer.
pub const MAX_EVIDENCE_SPANS_PER_ANSWER: usize = 3;
/// Length of a hex-encoded 32-byte token hash.
pub const TOKEN_HASH_HEX_LEN: usize = 64;

/// Notice attached to every evidence-only report. Wording deliberately
/// avoids any numeric judgement: there is none to show.
pub const EVIDENCE_ONLY_NOTICE: &str = "Evidence extracted verbatim from \
candidate answers. No rating, verdict, or recommendation is included; a \
named human reviewer must assess these answers and decide.";

/// A question a named human has approved for the candidate. `rubric_hint`
/// is HR-internal guidance for the human reviewer; it is never projected to
/// the candidate portal (see module docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedQuestion {
    pub id: String,
    pub text: String,
    pub rubric_hint: String,
}

/// One candidate answer. Stored trimmed; exactly one per question id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateInterviewAnswer {
    pub question_id: String,
    pub text: String,
}

/// Lifecycle of a candidate interview session.
///
/// `Draft -> Sent -> Opened -> InProgress -> Submitted -> Reviewed` only.
/// `Reviewed` is terminal and written by a named human reviewer; there is
/// no path back and no expiry state (expiry is a guard, see module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CandidateInterviewState {
    Draft,
    Sent,
    Opened,
    InProgress,
    Submitted,
    Reviewed,
}

impl CandidateInterviewState {
    /// Stable lowercase label matching the proposed DB CHECK constraint.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Sent => "sent",
            Self::Opened => "opened",
            Self::InProgress => "in_progress",
            Self::Submitted => "submitted",
            Self::Reviewed => "reviewed",
        }
    }
}

impl fmt::Display for CandidateInterviewState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed rejection reasons for every state-machine rule in this module.
/// No error is ever swallowed into a partial mutation: callers validate
/// fully before mutating, so a failed call leaves the session unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CandidateInterviewError {
    /// Action attempted from a state that does not allow it.
    WrongState {
        action: &'static str,
        state: CandidateInterviewState,
    },
    /// `send` requires a named human approver (`approved_by` non-empty).
    MissingApprover,
    /// `send` requires at least one approved question.
    NoQuestions,
    /// `send` requires a frozen consent notice version.
    MissingConsentVersion,
    /// Operator/reviewer id was empty or whitespace-only.
    EmptyOperator { field: &'static str },
    /// Id field was empty or whitespace-only.
    EmptyId { field: &'static str },
    /// A question id or text was empty/whitespace-only.
    InvalidQuestion { question_id: String },
    /// Two questions share one id.
    DuplicateQuestionId { question_id: String },
    /// Stored token hash is not 64 hex chars. The ipc layer must supply a
    /// SHA-256 hex digest computed outside this module.
    InvalidTokenHash,
    /// `expires_at` missing or not strictly after `now` at send time.
    InvalidExpiry,
    /// `now > expires_at` (boundary: `now == expires_at` is still valid).
    Expired { expires_at: i64, now: i64 },
    /// Answer/question/span references a question id not in the session.
    UnknownQuestion { question_id: String },
    /// An answer already exists for this question (answers are write-once).
    DuplicateAnswer { question_id: String },
    /// Answer text was empty or whitespace-only.
    EmptyAnswer { question_id: String },
    /// Single trimmed answer exceeds [`MAX_ANSWER_CHARS`].
    AnswerTooLong { question_id: String, chars: usize },
    /// Sum of trimmed answers would exceed [`MAX_TOTAL_ANSWER_CHARS`].
    TotalAnswersTooLong { chars: usize },
    /// Final `submit` with unanswered questions (single-submit is final,
    /// so a partial submission would strand the candidate).
    IncompleteSubmission { answered: usize, required: usize },
    /// Evidence span references a question with no stored answer.
    MissingAnswer { question_id: String },
    /// Evidence quote is not a verbatim substring of the stored answer;
    /// hallucinated/fabricated quotes reject the whole report.
    EvidenceQuoteNotVerbatim { question_id: String },
    /// Evidence quote was empty/whitespace-only.
    EvidenceQuoteEmpty { question_id: String },
    /// Evidence quote exceeds [`MAX_EVIDENCE_QUOTE_CHARS`].
    EvidenceQuoteTooLong { question_id: String, chars: usize },
    /// Evidence rationale was empty/whitespace-only.
    EvidenceRationaleEmpty { question_id: String },
    /// Evidence rationale exceeds [`MAX_EVIDENCE_RATIONALE_CHARS`].
    EvidenceRationaleTooLong { question_id: String, chars: usize },
    /// More than [`MAX_EVIDENCE_SPANS_PER_ANSWER`] spans for one answer.
    TooManyEvidenceSpans { question_id: String, count: usize },
    /// The extractor itself failed; its message is preserved verbatim.
    ExtractorFailed {
        question_id: String,
        message: String,
    },
}

impl fmt::Display for CandidateInterviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongState { action, state } => {
                write!(f, "cannot {action} while session is {state}")
            }
            Self::MissingApprover => {
                write!(f, "a named human approver is required before sending")
            }
            Self::NoQuestions => write!(f, "at least one approved question is required"),
            Self::MissingConsentVersion => {
                write!(f, "a consent notice version is required before sending")
            }
            Self::EmptyOperator { field } => write!(f, "{field} must be a named human"),
            Self::EmptyId { field } => write!(f, "{field} must not be empty"),
            Self::InvalidQuestion { question_id } => {
                write!(f, "question {question_id:?} needs a non-empty id and text")
            }
            Self::DuplicateQuestionId { question_id } => {
                write!(f, "duplicate question id {question_id:?}")
            }
            Self::InvalidTokenHash => {
                write!(
                    f,
                    "token hash must be 64 hex chars (SHA-256 computed by ipc)"
                )
            }
            Self::InvalidExpiry => {
                write!(f, "expires_at must be set and strictly after now")
            }
            Self::Expired { expires_at, now } => {
                write!(f, "interview expired at {expires_at} (now {now})")
            }
            Self::UnknownQuestion { question_id } => {
                write!(f, "unknown question id {question_id:?}")
            }
            Self::DuplicateAnswer { question_id } => {
                write!(f, "question {question_id:?} already has an answer")
            }
            Self::EmptyAnswer { question_id } => {
                write!(f, "answer for {question_id:?} must not be empty")
            }
            Self::AnswerTooLong { question_id, chars } => write!(
                f,
                "answer for {question_id:?} is {chars} chars (max {MAX_ANSWER_CHARS})"
            ),
            Self::TotalAnswersTooLong { chars } => write!(
                f,
                "answers total {chars} chars (max {MAX_TOTAL_ANSWER_CHARS})"
            ),
            Self::IncompleteSubmission { answered, required } => write!(
                f,
                "all {required} questions must be answered before submitting ({answered} answered)"
            ),
            Self::MissingAnswer { question_id } => {
                write!(f, "no stored answer for question {question_id:?}")
            }
            Self::EvidenceQuoteNotVerbatim { question_id } => write!(
                f,
                "evidence quote for {question_id:?} is not verbatim in the answer"
            ),
            Self::EvidenceQuoteEmpty { question_id } => {
                write!(f, "evidence quote for {question_id:?} must not be empty")
            }
            Self::EvidenceQuoteTooLong { question_id, chars } => write!(
                f,
                "evidence quote for {question_id:?} is {chars} chars (max {MAX_EVIDENCE_QUOTE_CHARS})"
            ),
            Self::EvidenceRationaleEmpty { question_id } => {
                write!(
                    f,
                    "evidence rationale for {question_id:?} must not be empty"
                )
            }
            Self::EvidenceRationaleTooLong { question_id, chars } => write!(
                f,
                "evidence rationale for {question_id:?} is {chars} chars (max {MAX_EVIDENCE_RATIONALE_CHARS})"
            ),
            Self::TooManyEvidenceSpans { question_id, count } => write!(
                f,
                "{count} evidence spans for {question_id:?} (max {MAX_EVIDENCE_SPANS_PER_ANSWER})"
            ),
            Self::ExtractorFailed {
                question_id,
                message,
            } => write!(f, "extractor failed for {question_id:?}: {message}"),
        }
    }
}

impl std::error::Error for CandidateInterviewError {}

fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// True when `token_hash_hex` is exactly 64 ASCII hex chars (32 bytes,
/// upper- or lowercase). Length/format checks are not secret-dependent;
/// content comparison must go through [`constant_time_token_hash_eq`].
pub fn token_is_wellformed(token_hash_hex: &str) -> bool {
    token_hash_hex.len() == TOKEN_HASH_HEX_LEN
        && token_hash_hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Constant-time equality for two token hashes. Returns false (without
/// comparing content) when either side is not well-formed 64-char hex —
/// malformed input is public format information, not a secret. For
/// well-formed inputs every byte is folded in with XOR and there is no
/// early exit; hex case is normalised per byte so `AB…` equals `ab…`.
pub fn constant_time_token_hash_eq(a: &str, b: &str) -> bool {
    if !token_is_wellformed(a) || !token_is_wellformed(b) {
        return false;
    }
    let mut diff: u8 = 0;
    for (left, right) in a.bytes().zip(b.bytes()) {
        diff |= left.to_ascii_lowercase() ^ right.to_ascii_lowercase();
    }
    diff == 0
}

/// Validate the question list (non-empty ids/text, unique ids). Shared by
/// construction and `send` so directly-mutated pub fields cannot smuggle
/// an invalid list past the send gate.
fn validate_questions(questions: &[ApprovedQuestion]) -> Result<(), CandidateInterviewError> {
    for (index, question) in questions.iter().enumerate() {
        if question.id.trim().is_empty() || question.text.trim().is_empty() {
            return Err(CandidateInterviewError::InvalidQuestion {
                question_id: if question.id.trim().is_empty() {
                    format!("#{index}")
                } else {
                    question.id.clone()
                },
            });
        }
        if questions[..index]
            .iter()
            .any(|earlier| earlier.id == question.id)
        {
            return Err(CandidateInterviewError::DuplicateQuestionId {
                question_id: question.id.clone(),
            });
        }
    }
    Ok(())
}

/// One candidate interview invitation and its lifecycle state.
///
/// Construct in `Draft` via [`CandidateInterviewSession::new`] (a Draft may
/// be incomplete: no approver, no questions yet), approve with
/// [`approve`](Self::approve), then [`send`](Self::send) freezes the gate:
/// approver + ≥1 question + consent version + valid hash + future expiry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateInterviewSession {
    pub id: String,
    pub application_id: String,
    /// SHA-256 hex of the raw bearer token, computed by the ipc caller.
    /// The raw token itself is never stored here.
    pub token_hash_hex: String,
    pub questions: Vec<ApprovedQuestion>,
    pub state: CandidateInterviewState,
    pub sent_at: Option<i64>,
    pub opened_at: Option<i64>,
    /// Inclusive expiry boundary in unix seconds: valid while
    /// `now <= expires_at`. `None` only before `send`.
    pub expires_at: Option<i64>,
    pub submitted_at: Option<i64>,
    pub reviewed_at: Option<i64>,
    /// Frozen at send; the portal must show the matching notice text.
    pub consent_notice_version: String,
    pub answers: Vec<CandidateInterviewAnswer>,
    /// Named human who approved sending. Empty until `approve` is called.
    pub approved_by: String,
    /// Named human who reviewed the submitted answers. Empty until
    /// `mark_reviewed` succeeds; the module records no judgement of theirs.
    pub reviewed_by: String,
}

impl CandidateInterviewSession {
    /// Create a Draft session. `token_hash_hex` must be supplied by the
    /// caller as a SHA-256 hex digest computed outside this module (std has
    /// no SHA-256; none is faked here). Approver/questions/consent may be
    /// filled in later while Draft — `send` is the gate that requires them.
    pub fn new(
        id: &str,
        application_id: &str,
        token_hash_hex: &str,
        questions: Vec<ApprovedQuestion>,
        consent_notice_version: &str,
        expires_at: Option<i64>,
    ) -> Result<Self, CandidateInterviewError> {
        if id.trim().is_empty() {
            return Err(CandidateInterviewError::EmptyId { field: "id" });
        }
        if application_id.trim().is_empty() {
            return Err(CandidateInterviewError::EmptyId {
                field: "application_id",
            });
        }
        if !token_is_wellformed(token_hash_hex) {
            return Err(CandidateInterviewError::InvalidTokenHash);
        }
        validate_questions(&questions)?;
        Ok(Self {
            id: id.trim().to_owned(),
            application_id: application_id.trim().to_owned(),
            token_hash_hex: token_hash_hex.to_owned(),
            questions,
            state: CandidateInterviewState::Draft,
            sent_at: None,
            opened_at: None,
            expires_at,
            submitted_at: None,
            reviewed_at: None,
            consent_notice_version: consent_notice_version.trim().to_owned(),
            answers: Vec::new(),
            approved_by: String::new(),
            reviewed_by: String::new(),
        })
    }

    /// Record the named human approver. Draft only; approving after send
    /// would rewrite who authorised the frozen question set.
    pub fn approve(&mut self, operator_id: &str) -> Result<(), CandidateInterviewError> {
        if self.state != CandidateInterviewState::Draft {
            return Err(CandidateInterviewError::WrongState {
                action: "approve",
                state: self.state,
            });
        }
        let operator_id = operator_id.trim();
        if operator_id.is_empty() {
            return Err(CandidateInterviewError::EmptyOperator {
                field: "approved_by",
            });
        }
        self.approved_by = operator_id.to_owned();
        Ok(())
    }

    /// `Draft -> Sent`. Requires non-empty `approved_by`, ≥1 valid unique
    /// question, non-empty `consent_notice_version`, well-formed token
    /// hash, and `expires_at` strictly after `now`. Revalidates everything
    /// so pub-field mutation cannot bypass the gate.
    pub fn send(&mut self, now: i64) -> Result<(), CandidateInterviewError> {
        if self.state != CandidateInterviewState::Draft {
            return Err(CandidateInterviewError::WrongState {
                action: "send",
                state: self.state,
            });
        }
        if self.approved_by.trim().is_empty() {
            return Err(CandidateInterviewError::MissingApprover);
        }
        if self.questions.is_empty() {
            return Err(CandidateInterviewError::NoQuestions);
        }
        validate_questions(&self.questions)?;
        if self.consent_notice_version.trim().is_empty() {
            return Err(CandidateInterviewError::MissingConsentVersion);
        }
        if !token_is_wellformed(&self.token_hash_hex) {
            return Err(CandidateInterviewError::InvalidTokenHash);
        }
        match self.expires_at {
            Some(expires_at) if expires_at > now => {}
            _ => return Err(CandidateInterviewError::InvalidExpiry),
        }
        self.sent_at = Some(now);
        self.state = CandidateInterviewState::Sent;
        Ok(())
    }

    /// True when `now > expires_at` (inclusive boundary: `now ==
    /// expires_at` is still valid). Sessions without an expiry (pre-send
    /// Drafts) are never expired.
    pub fn is_expired(&self, now: i64) -> bool {
        self.expires_at.is_some_and(|expires_at| now > expires_at)
    }

    fn require_not_expired(&self, now: i64) -> Result<(), CandidateInterviewError> {
        if self.is_expired(now) {
            return Err(CandidateInterviewError::Expired {
                expires_at: self.expires_at.unwrap_or(now),
                now,
            });
        }
        Ok(())
    }

    /// `Sent -> Opened`: the candidate opened the invitation. Rejects an
    /// already-expired link instead of recording a late open.
    pub fn mark_opened(&mut self, now: i64) -> Result<(), CandidateInterviewError> {
        if self.state != CandidateInterviewState::Sent {
            return Err(CandidateInterviewError::WrongState {
                action: "mark_opened",
                state: self.state,
            });
        }
        self.require_not_expired(now)?;
        self.opened_at = Some(now);
        self.state = CandidateInterviewState::Opened;
        Ok(())
    }

    /// `Opened -> InProgress`: the candidate started answering.
    pub fn begin_answering(&mut self) -> Result<(), CandidateInterviewError> {
        if self.state != CandidateInterviewState::Opened {
            return Err(CandidateInterviewError::WrongState {
                action: "begin_answering",
                state: self.state,
            });
        }
        self.state = CandidateInterviewState::InProgress;
        Ok(())
    }

    /// Stored answer for a question, if any.
    pub fn answer_for(&self, question_id: &str) -> Option<&CandidateInterviewAnswer> {
        self.answers
            .iter()
            .find(|answer| answer.question_id == question_id)
    }

    /// Record one answer while `InProgress`, strictly before expiry
    /// (`now > expires_at` → `Expired`; `now == expires_at` is valid).
    /// Answers are write-once per question — there is no edit path, in
    /// `InProgress` or after. Stored trimmed; empty/whitespace, unknown,
    /// duplicate, per-answer-cap and total-cap violations change nothing.
    pub fn submit_answer(
        &mut self,
        question_id: &str,
        text: &str,
        now: i64,
    ) -> Result<(), CandidateInterviewError> {
        if self.state != CandidateInterviewState::InProgress {
            return Err(CandidateInterviewError::WrongState {
                action: "submit_answer",
                state: self.state,
            });
        }
        self.require_not_expired(now)?;
        let question_id = question_id.trim();
        if !self.questions.iter().any(|q| q.id == question_id) {
            return Err(CandidateInterviewError::UnknownQuestion {
                question_id: question_id.to_owned(),
            });
        }
        if self.answer_for(question_id).is_some() {
            return Err(CandidateInterviewError::DuplicateAnswer {
                question_id: question_id.to_owned(),
            });
        }
        let text = text.trim();
        if text.is_empty() {
            return Err(CandidateInterviewError::EmptyAnswer {
                question_id: question_id.to_owned(),
            });
        }
        let chars = char_count(text);
        if chars > MAX_ANSWER_CHARS {
            return Err(CandidateInterviewError::AnswerTooLong {
                question_id: question_id.to_owned(),
                chars,
            });
        }
        let total: usize = self.answers.iter().map(|a| char_count(&a.text)).sum();
        if total + chars > MAX_TOTAL_ANSWER_CHARS {
            return Err(CandidateInterviewError::TotalAnswersTooLong {
                chars: total + chars,
            });
        }
        self.answers.push(CandidateInterviewAnswer {
            question_id: question_id.to_owned(),
            text: text.to_owned(),
        });
        Ok(())
    }

    /// `InProgress -> Submitted`: final, irreversible single submit.
    /// Requires every question answered and `now <= expires_at`. After
    /// this, all answer mutations are rejected with `WrongState`.
    pub fn submit(&mut self, now: i64) -> Result<(), CandidateInterviewError> {
        if self.state != CandidateInterviewState::InProgress {
            return Err(CandidateInterviewError::WrongState {
                action: "submit",
                state: self.state,
            });
        }
        self.require_not_expired(now)?;
        if self.answers.len() != self.questions.len() {
            return Err(CandidateInterviewError::IncompleteSubmission {
                answered: self.answers.len(),
                required: self.questions.len(),
            });
        }
        self.submitted_at = Some(now);
        self.state = CandidateInterviewState::Submitted;
        Ok(())
    }

    /// Atomically record a batch of answers and submit (the portal POST
    /// shape). Trialled on a clone first: any invalid entry (unknown,
    /// duplicate, empty, over a cap, expired) rejects the whole batch and
    /// leaves this session untouched in `InProgress`.
    pub fn submit_answers(
        &mut self,
        answers: &[(String, String)],
        now: i64,
    ) -> Result<(), CandidateInterviewError> {
        let mut trial = self.clone();
        for (question_id, text) in answers {
            trial.submit_answer(question_id, text, now)?;
        }
        trial.submit(now)?;
        *self = trial;
        Ok(())
    }

    /// `Submitted -> Reviewed`: a named human has reviewed the answers.
    /// This module records only who/when — never their judgement, rating,
    /// or decision, which live in the human's own workflow.
    pub fn mark_reviewed(
        &mut self,
        reviewer_id: &str,
        now: i64,
    ) -> Result<(), CandidateInterviewError> {
        if self.state != CandidateInterviewState::Submitted {
            return Err(CandidateInterviewError::WrongState {
                action: "mark_reviewed",
                state: self.state,
            });
        }
        let reviewer_id = reviewer_id.trim();
        if reviewer_id.is_empty() {
            return Err(CandidateInterviewError::EmptyOperator {
                field: "reviewed_by",
            });
        }
        self.reviewed_by = reviewer_id.to_owned();
        self.reviewed_at = Some(now);
        self.state = CandidateInterviewState::Reviewed;
        Ok(())
    }

    /// Verify a presented raw bearer token against the stored hash.
    /// `hash_token_hex` is a CONTRACT parameter supplied by the caller: the
    /// ipc layer passes its real SHA-256 hex function (std has no SHA-256,
    /// so this module never hashes and never fakes a hash). Comparison is
    /// constant-time over the fixed 64-char form.
    pub fn verify_token_with(
        &self,
        presented_token: &str,
        hash_token_hex: impl Fn(&str) -> String,
    ) -> bool {
        let presented_hash = hash_token_hex(presented_token);
        constant_time_token_hash_eq(&presented_hash, &self.token_hash_hex)
    }
}

/// One validated evidence span: a verbatim quote from a candidate answer
/// plus the extractor's rationale for surfacing it. By construction there
/// is NO score, rating, verdict, recommendation, or pass/fail field —
/// a human reviewer assesses the quote themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceSpan {
    pub quote: String,
    pub rationale: String,
}

/// Evidence extraction interface for the ipc layer's AI assistant.
/// Implementations may call a provider, but must return only verbatim
/// quotes + rationales; [`evidence_only_report`] revalidates every span
/// against the stored answer before a human ever sees it, so a fabricating
/// extractor cannot inject quotes the candidate never wrote.
pub trait EvidenceExtractor {
    fn extract(
        &self,
        question: &ApprovedQuestion,
        answer: &CandidateInterviewAnswer,
    ) -> Result<EvidenceSpan, String>;
}

/// Evidence for one question, grouped for the human reviewer. `answer_text`
/// is `None` only for hand-constructed sessions that bypass `submit`'s
/// completeness gate; spans always carry their own verbatim quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceReportItem {
    pub question_id: String,
    pub question_text: String,
    pub answer_text: Option<String>,
    pub spans: Vec<EvidenceSpan>,
}

/// The only AI-derived artefact a human reviewer receives from this flow:
/// verbatim evidence grouped by question, plus [`EVIDENCE_ONLY_NOTICE`].
/// There is deliberately no score/verdict/recommendation field to fill in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceOnlyReport {
    pub session_id: String,
    pub application_id: String,
    pub consent_notice_version: String,
    pub notice: String,
    pub items: Vec<EvidenceReportItem>,
}

/// Run `extractor` once per answered question (in question order) and
/// collect `(question_id, span)` pairs. Only valid once the candidate has
/// Submitted (or been Reviewed); extractor failures are wrapped, never
/// hidden. Feed the result to [`evidence_only_report`] for validation.
pub fn extract_evidence(
    session: &CandidateInterviewSession,
    extractor: &dyn EvidenceExtractor,
) -> Result<Vec<(String, EvidenceSpan)>, CandidateInterviewError> {
    if !matches!(
        session.state,
        CandidateInterviewState::Submitted | CandidateInterviewState::Reviewed
    ) {
        return Err(CandidateInterviewError::WrongState {
            action: "extract_evidence",
            state: session.state,
        });
    }
    let mut spans = Vec::new();
    for question in &session.questions {
        if let Some(answer) = session.answer_for(&question.id) {
            let span = extractor.extract(question, answer).map_err(|message| {
                CandidateInterviewError::ExtractorFailed {
                    question_id: question.id.clone(),
                    message,
                }
            })?;
            spans.push((question.id.clone(), span));
        }
    }
    Ok(spans)
}

/// Validate extractor spans against the stored answers and build the
/// evidence-only report for a human reviewer.
///
/// Rules (fail-closed, whole report rejected on any violation):
/// session must be Submitted/Reviewed; every span's question must exist
/// and have a stored answer; the trimmed quote must be a verbatim
/// (exact, case-sensitive) substring of that stored answer — fabricated
/// quotes are rejected; quote/rationale length caps apply; at most
/// [`MAX_EVIDENCE_SPANS_PER_ANSWER`] spans per answer. Stored spans are
/// the trimmed forms. The output contains no score of any kind.
pub fn evidence_only_report(
    session: &CandidateInterviewSession,
    spans: &[(String, EvidenceSpan)],
) -> Result<EvidenceOnlyReport, CandidateInterviewError> {
    if !matches!(
        session.state,
        CandidateInterviewState::Submitted | CandidateInterviewState::Reviewed
    ) {
        return Err(CandidateInterviewError::WrongState {
            action: "evidence_only_report",
            state: session.state,
        });
    }
    let mut items: Vec<EvidenceReportItem> = session
        .questions
        .iter()
        .map(|question| EvidenceReportItem {
            question_id: question.id.clone(),
            question_text: question.text.clone(),
            answer_text: session
                .answer_for(&question.id)
                .map(|answer| answer.text.clone()),
            spans: Vec::new(),
        })
        .collect();

    for (question_id, span) in spans {
        let item = items
            .iter_mut()
            .find(|item| item.question_id == *question_id)
            .ok_or_else(|| CandidateInterviewError::UnknownQuestion {
                question_id: question_id.clone(),
            })?;
        let answer = session.answer_for(question_id).ok_or_else(|| {
            CandidateInterviewError::MissingAnswer {
                question_id: question_id.clone(),
            }
        })?;
        let quote = span.quote.trim();
        if quote.is_empty() {
            return Err(CandidateInterviewError::EvidenceQuoteEmpty {
                question_id: question_id.clone(),
            });
        }
        let quote_chars = char_count(quote);
        if quote_chars > MAX_EVIDENCE_QUOTE_CHARS {
            return Err(CandidateInterviewError::EvidenceQuoteTooLong {
                question_id: question_id.clone(),
                chars: quote_chars,
            });
        }
        let rationale = span.rationale.trim();
        if rationale.is_empty() {
            return Err(CandidateInterviewError::EvidenceRationaleEmpty {
                question_id: question_id.clone(),
            });
        }
        let rationale_chars = char_count(rationale);
        if rationale_chars > MAX_EVIDENCE_RATIONALE_CHARS {
            return Err(CandidateInterviewError::EvidenceRationaleTooLong {
                question_id: question_id.clone(),
                chars: rationale_chars,
            });
        }
        if !answer.text.contains(quote) {
            return Err(CandidateInterviewError::EvidenceQuoteNotVerbatim {
                question_id: question_id.clone(),
            });
        }
        if item.spans.len() >= MAX_EVIDENCE_SPANS_PER_ANSWER {
            return Err(CandidateInterviewError::TooManyEvidenceSpans {
                question_id: question_id.clone(),
                count: item.spans.len() + 1,
            });
        }
        item.spans.push(EvidenceSpan {
            quote: quote.to_owned(),
            rationale: rationale.to_owned(),
        });
    }

    Ok(EvidenceOnlyReport {
        session_id: session.id.clone(),
        application_id: session.application_id.clone(),
        consent_notice_version: session.consent_notice_version.clone(),
        notice: EVIDENCE_ONLY_NOTICE.to_owned(),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn questions() -> Vec<ApprovedQuestion> {
        vec![
            ApprovedQuestion {
                id: "q1".into(),
                text: "Tell me about a hard bug you fixed.".into(),
                rubric_hint: "depth of debugging".into(),
            },
            ApprovedQuestion {
                id: "q2".into(),
                text: "How do you handle disagreement in a team?".into(),
                rubric_hint: "collaboration".into(),
            },
        ]
    }

    fn draft() -> CandidateInterviewSession {
        CandidateInterviewSession::new(
            "sess-1",
            "app-1",
            HASH,
            questions(),
            "notice-v1",
            Some(2000),
        )
        .unwrap()
    }

    fn sent() -> CandidateInterviewSession {
        let mut session = draft();
        session.approve(" hr-lead-7 ").unwrap();
        session.send(1000).unwrap();
        session
    }

    fn in_progress() -> CandidateInterviewSession {
        let mut session = sent();
        session.mark_opened(1100).unwrap();
        session.begin_answering().unwrap();
        session
    }

    fn submitted() -> CandidateInterviewSession {
        let mut session = in_progress();
        session
            .submit_answer("q1", "I fixed a race condition in the cache.", 1200)
            .unwrap();
        session
            .submit_answer("q2", "I proposed a spike and we prototyped both.", 1200)
            .unwrap();
        session.submit(1300).unwrap();
        session
    }

    /// Trivial test double (NOT a hash function): maps the one correct raw
    /// token to HASH and everything else to a different well-formed hash,
    /// so `verify_token_with` plumbing can be tested without faking SHA-256.
    fn fake_hash_token_hex(token: &str) -> String {
        if token == "raw-correct-token" {
            HASH.to_owned()
        } else {
            "f".repeat(64)
        }
    }

    /// Trivial fake extractor: first sentence of the answer, verbatim.
    struct FirstSentenceExtractor;

    impl EvidenceExtractor for FirstSentenceExtractor {
        fn extract(
            &self,
            question: &ApprovedQuestion,
            answer: &CandidateInterviewAnswer,
        ) -> Result<EvidenceSpan, String> {
            let quote = match answer.text.find('.') {
                Some(index) => &answer.text[..=index],
                None => &answer.text,
            };
            Ok(EvidenceSpan {
                quote: quote.to_owned(),
                rationale: format!("opening statement for question {}", question.id),
            })
        }
    }

    struct HallucinatingExtractor;

    impl EvidenceExtractor for HallucinatingExtractor {
        fn extract(
            &self,
            _question: &ApprovedQuestion,
            _answer: &CandidateInterviewAnswer,
        ) -> Result<EvidenceSpan, String> {
            Ok(EvidenceSpan {
                quote: "i led a team of fifty engineers".into(),
                rationale: "fabricated".into(),
            })
        }
    }

    #[test]
    fn happy_path_draft_to_reviewed() {
        let mut session = draft();
        assert_eq!(session.state, CandidateInterviewState::Draft);
        session.approve("hr-lead-7").unwrap();
        assert_eq!(session.approved_by, "hr-lead-7");
        session.send(1000).unwrap();
        assert_eq!(session.state, CandidateInterviewState::Sent);
        assert_eq!(session.sent_at, Some(1000));
        session.mark_opened(1100).unwrap();
        assert_eq!(session.state, CandidateInterviewState::Opened);
        assert_eq!(session.opened_at, Some(1100));
        session.begin_answering().unwrap();
        assert_eq!(session.state, CandidateInterviewState::InProgress);
        session
            .submit_answer("q1", "  I fixed a race condition in the cache. ", 1200)
            .unwrap();
        // stored trimmed, exactly one per question
        assert_eq!(
            session.answer_for("q1").unwrap().text,
            "I fixed a race condition in the cache."
        );
        session
            .submit_answer("q2", "I proposed a spike and we prototyped both.", 1200)
            .unwrap();
        session.submit(1300).unwrap();
        assert_eq!(session.state, CandidateInterviewState::Submitted);
        assert_eq!(session.submitted_at, Some(1300));
        session.mark_reviewed("hiring-manager-3", 1400).unwrap();
        assert_eq!(session.state, CandidateInterviewState::Reviewed);
        assert_eq!(session.reviewed_by, "hiring-manager-3");
        assert_eq!(session.reviewed_at, Some(1400));
    }

    #[test]
    fn happy_path_batch_submit_answers() {
        let mut session = in_progress();
        session
            .submit_answers(
                &[
                    ("q1".into(), "Answer one.".into()),
                    ("q2".into(), "Answer two.".into()),
                ],
                1200,
            )
            .unwrap();
        assert_eq!(session.state, CandidateInterviewState::Submitted);
        assert_eq!(session.answers.len(), 2);
    }

    #[test]
    fn batch_submit_is_atomic_on_bad_entry() {
        let mut session = in_progress();
        let error = session
            .submit_answers(
                &[
                    ("q1".into(), "Fine.".into()),
                    ("nope".into(), "Bad.".into()),
                ],
                1200,
            )
            .unwrap_err();
        assert!(matches!(
            error,
            CandidateInterviewError::UnknownQuestion { .. }
        ));
        assert_eq!(session.state, CandidateInterviewState::InProgress);
        assert!(session.answers.is_empty());
    }

    #[test]
    fn send_without_approver_rejected() {
        let mut session = draft();
        assert_eq!(
            session.send(1000),
            Err(CandidateInterviewError::MissingApprover)
        );
        assert_eq!(session.state, CandidateInterviewState::Draft);
    }

    #[test]
    fn send_with_no_questions_rejected() {
        let mut session =
            CandidateInterviewSession::new("s", "a", HASH, vec![], "notice-v1", Some(2000))
                .unwrap();
        session.approve("hr-1").unwrap();
        assert_eq!(
            session.send(1000),
            Err(CandidateInterviewError::NoQuestions)
        );
    }

    #[test]
    fn send_without_consent_version_rejected() {
        let mut session =
            CandidateInterviewSession::new("s", "a", HASH, questions(), "  ", Some(2000)).unwrap();
        session.approve("hr-1").unwrap();
        assert_eq!(
            session.send(1000),
            Err(CandidateInterviewError::MissingConsentVersion)
        );
    }

    #[test]
    fn illegal_transitions_rejected() {
        let mut session = draft();
        assert!(matches!(
            session.mark_opened(1000),
            Err(CandidateInterviewError::WrongState { .. })
        ));
        assert!(matches!(
            session.begin_answering(),
            Err(CandidateInterviewError::WrongState { .. })
        ));
        session.approve("hr-1").unwrap();
        session.send(1000).unwrap();
        // double-send from Sent
        assert!(matches!(
            session.send(1000),
            Err(CandidateInterviewError::WrongState { .. })
        ));
    }

    #[test]
    fn answer_before_in_progress_rejected() {
        let mut session = sent();
        assert!(matches!(
            session.submit_answer("q1", "text", 1100),
            Err(CandidateInterviewError::WrongState { .. })
        ));
        session.mark_opened(1100).unwrap();
        // Opened but not yet InProgress: still rejected.
        assert!(matches!(
            session.submit_answer("q1", "text", 1100),
            Err(CandidateInterviewError::WrongState { .. })
        ));
    }

    #[test]
    fn expired_submit_rejected_boundary_inclusive() {
        let mut session = in_progress();
        // now == expires_at (2000) is the last valid second.
        session
            .submit_answer("q1", "On the boundary.", 2000)
            .unwrap();
        let error = session.submit_answer("q2", "Too late.", 2001).unwrap_err();
        assert_eq!(
            error,
            CandidateInterviewError::Expired {
                expires_at: 2000,
                now: 2001
            }
        );
        // Final submit is also expiry-gated; nothing was recorded for q2.
        assert!(matches!(
            session.submit(2001),
            Err(CandidateInterviewError::Expired { .. })
        ));
        assert!(session.is_expired(2001));
        assert!(!session.is_expired(2000));
    }

    #[test]
    fn duplicate_unknown_and_empty_answers_rejected() {
        let mut session = in_progress();
        session.submit_answer("q1", "First.", 1200).unwrap();
        assert_eq!(
            session.submit_answer("q1", "Second attempt.", 1200),
            Err(CandidateInterviewError::DuplicateAnswer {
                question_id: "q1".into()
            })
        );
        assert!(matches!(
            session.submit_answer("q9", "text", 1200),
            Err(CandidateInterviewError::UnknownQuestion { .. })
        ));
        assert!(matches!(
            session.submit_answer("q2", "   ", 1200),
            Err(CandidateInterviewError::EmptyAnswer { .. })
        ));
        assert_eq!(session.answers.len(), 1);
    }

    #[test]
    fn oversized_answers_rejected() {
        let mut session = in_progress();
        let too_long = "x".repeat(MAX_ANSWER_CHARS + 1);
        assert!(matches!(
            session.submit_answer("q1", &too_long, 1200),
            Err(CandidateInterviewError::AnswerTooLong { .. })
        ));
        assert!(session.answers.is_empty());
    }

    #[test]
    fn total_answer_cap_rejected() {
        let many: Vec<ApprovedQuestion> = (1..=6)
            .map(|i| ApprovedQuestion {
                id: format!("q{i}"),
                text: format!("Question {i}?"),
                rubric_hint: String::new(),
            })
            .collect();
        let mut session =
            CandidateInterviewSession::new("s", "a", HASH, many, "notice-v1", Some(9000)).unwrap();
        session.approve("hr-1").unwrap();
        session.send(1000).unwrap();
        session.mark_opened(1100).unwrap();
        session.begin_answering().unwrap();
        let block = "x".repeat(MAX_ANSWER_CHARS);
        for i in 1..=5 {
            session
                .submit_answer(&format!("q{i}"), &block, 1200)
                .unwrap();
        }
        // 5 * 4000 = 20000 = cap exactly; one more char exceeds the total.
        assert!(matches!(
            session.submit_answer("q6", "y", 1200),
            Err(CandidateInterviewError::TotalAnswersTooLong { .. })
        ));
    }

    #[test]
    fn edit_after_submit_rejected() {
        let mut session = submitted();
        assert!(matches!(
            session.submit_answer("q1", "edited", 1400),
            Err(CandidateInterviewError::WrongState { .. })
        ));
        assert!(matches!(
            session.submit(1400),
            Err(CandidateInterviewError::WrongState { .. })
        ));
        session.mark_reviewed("reviewer-1", 1500).unwrap();
        assert!(matches!(
            session.submit_answer("q1", "edited", 1500),
            Err(CandidateInterviewError::WrongState { .. })
        ));
        assert_eq!(
            session.answer_for("q1").unwrap().text,
            "I fixed a race condition in the cache."
        );
    }

    #[test]
    fn incomplete_submit_rejected() {
        let mut session = in_progress();
        session.submit_answer("q1", "Only one.", 1200).unwrap();
        assert!(matches!(
            session.submit(1200),
            Err(CandidateInterviewError::IncompleteSubmission { .. })
        ));
        assert_eq!(session.state, CandidateInterviewState::InProgress);
    }

    #[test]
    fn review_requires_submitted_and_named_human() {
        let mut session = in_progress();
        assert!(matches!(
            session.mark_reviewed("reviewer-1", 1200),
            Err(CandidateInterviewError::WrongState { .. })
        ));
        let mut session = submitted();
        assert_eq!(
            session.mark_reviewed("  ", 1400),
            Err(CandidateInterviewError::EmptyOperator {
                field: "reviewed_by"
            })
        );
        assert_eq!(session.state, CandidateInterviewState::Submitted);
    }

    #[test]
    fn token_wellformed_and_constant_time_compare() {
        assert!(token_is_wellformed(HASH));
        assert!(token_is_wellformed(&HASH.to_uppercase()));
        assert!(!token_is_wellformed(&HASH[..63]));
        assert!(!token_is_wellformed(&format!("{}g", &HASH[..63])));
        assert!(!token_is_wellformed(""));
        assert!(constant_time_token_hash_eq(HASH, HASH));
        assert!(constant_time_token_hash_eq(HASH, &HASH.to_uppercase()));
        let wrong = "f".repeat(64);
        assert!(!constant_time_token_hash_eq(HASH, &wrong));
        assert!(!constant_time_token_hash_eq(HASH, "short"));
    }

    #[test]
    fn wrong_token_compare_false_correct_token_true() {
        let session = draft();
        assert!(session.verify_token_with("raw-correct-token", fake_hash_token_hex));
        assert!(!session.verify_token_with("raw-wrong-token", fake_hash_token_hex));
        assert!(!session.verify_token_with("", fake_hash_token_hex));
    }

    #[test]
    fn evidence_report_from_fake_extractor() {
        let session = submitted();
        let spans = extract_evidence(&session, &FirstSentenceExtractor).unwrap();
        assert_eq!(spans.len(), 2);
        let report = evidence_only_report(&session, &spans).unwrap();
        assert_eq!(report.session_id, "sess-1");
        assert_eq!(report.consent_notice_version, "notice-v1");
        assert_eq!(report.notice, EVIDENCE_ONLY_NOTICE);
        assert_eq!(report.items.len(), 2);
        assert_eq!(report.items[0].question_id, "q1");
        assert_eq!(
            report.items[0].spans[0].quote,
            "I fixed a race condition in the cache."
        );
    }

    #[test]
    fn non_substring_evidence_quote_rejected() {
        let session = submitted();
        // Direct fabricated span.
        let error = evidence_only_report(
            &session,
            &[(
                "q1".into(),
                EvidenceSpan {
                    quote: "i led a team of fifty engineers".into(),
                    rationale: "fabricated".into(),
                },
            )],
        )
        .unwrap_err();
        assert_eq!(
            error,
            CandidateInterviewError::EvidenceQuoteNotVerbatim {
                question_id: "q1".into()
            }
        );
        // Same rejection when the fabrication comes from an extractor.
        let spans = extract_evidence(&session, &HallucinatingExtractor).unwrap();
        assert!(matches!(
            evidence_only_report(&session, &spans),
            Err(CandidateInterviewError::EvidenceQuoteNotVerbatim { .. })
        ));
    }

    #[test]
    fn evidence_caps_and_count_rejected() {
        let session = submitted();
        let long_quote = format!("{} I fixed", "x".repeat(MAX_EVIDENCE_QUOTE_CHARS));
        assert!(matches!(
            evidence_only_report(
                &session,
                &[(
                    "q1".into(),
                    EvidenceSpan {
                        quote: long_quote,
                        rationale: "r".into(),
                    }
                )]
            ),
            Err(CandidateInterviewError::EvidenceQuoteTooLong { .. })
        ));
        let span = |quote: &str| EvidenceSpan {
            quote: quote.into(),
            rationale: "relevant".into(),
        };
        let too_many = vec![
            ("q1".to_owned(), span("I fixed")),
            ("q1".to_owned(), span("a race condition")),
            ("q1".to_owned(), span("in the cache.")),
            ("q1".to_owned(), span("cache.")),
        ];
        assert!(matches!(
            evidence_only_report(&session, &too_many),
            Err(CandidateInterviewError::TooManyEvidenceSpans { .. })
        ));
    }

    #[test]
    fn evidence_requires_submitted_session() {
        let session = in_progress();
        assert!(matches!(
            evidence_only_report(&session, &[]),
            Err(CandidateInterviewError::WrongState { .. })
        ));
        assert!(matches!(
            extract_evidence(&session, &FirstSentenceExtractor),
            Err(CandidateInterviewError::WrongState { .. })
        ));
    }

    #[test]
    fn report_has_no_score_field_by_construction() {
        let session = submitted();
        let spans = extract_evidence(&session, &FirstSentenceExtractor).unwrap();
        let report = evidence_only_report(&session, &spans).unwrap();
        // Exhaustive destructuring: every field of every report type is
        // named here, so a score/verdict field cannot exist unnoticed —
        // adding one breaks this test's compilation until it is reviewed.
        let EvidenceOnlyReport {
            session_id,
            application_id,
            consent_notice_version,
            notice,
            items,
        } = &report;
        assert_eq!(session_id, "sess-1");
        assert_eq!(application_id, "app-1");
        assert_eq!(consent_notice_version, "notice-v1");
        assert!(!notice.is_empty());
        for item in items {
            let EvidenceReportItem {
                question_id,
                question_text,
                answer_text,
                spans,
            } = item;
            assert!(!question_id.is_empty());
            assert!(!question_text.is_empty());
            assert!(answer_text.is_some());
            for span in spans {
                let EvidenceSpan { quote, rationale } = span;
                assert!(!quote.is_empty());
                assert!(!rationale.is_empty());
            }
        }
        // Debug rendering exposes field names; none may be a judgement.
        // The notice itself negates these words ("No rating, verdict, or
        // recommendation…"), so strip it out before scanning the rest.
        let debug = format!("{report:?}")
            .to_lowercase()
            .replace(&report.notice.to_lowercase(), "");
        assert!(!debug.contains("score"));
        assert!(!debug.contains("verdict"));
        assert!(!debug.contains("rating"));
        assert!(!debug.contains("pass"));
        assert!(!debug.contains("recommend"));
    }
}
