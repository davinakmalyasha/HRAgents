//! Agent helpers: read-only, deterministic preparation for the HR operator.
//!
//! The product rule holds here: agents extract and communicate; deterministic
//! code decides; a named human gates every consequential outcome. Every helper
//! below only reads and explains. Nothing here approves, rejects, sends,
//! locks, deletes, or pays. The operator acts through the existing gated
//! operations; these helpers just remove the reading and copying work.

use super::{AppError, AppResult, AppService};
use hragents_core::ids::{EmployeeId, JobId, PayrollRunId};
use hragents_core::payroll::Severity;
use hragents_core::policy::{PolicyCorpus, PolicyDocument, PolicyHit};
use hragents_core::statutory::StatutoryReviewStatus;
use hragents_core::time::BusinessDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedApplication {
    pub application_id: String,
    pub candidate_name: String,
    pub stage: String,
    pub overall_bp: Option<i64>,
    pub sigma_bp: Option<i64>,
    pub flags: Vec<String>,
    pub has_evaluation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayrollReadiness {
    pub run_id: String,
    pub blocking: usize,
    pub warnings: usize,
    pub lines: usize,
    pub ready: bool,
    pub sentences: Vec<String>,
    pub reviews: Vec<StatutoryReviewStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttendanceFinding {
    pub kind: String,
    pub date: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentHealth {
    pub expiring: Vec<String>,
    pub overdue_requests: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefingItem {
    pub code: String,
    pub params: BTreeMap<String, String>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyBriefing {
    pub sentences: Vec<String>,
    #[serde(default)]
    pub items: Vec<BriefingItem>,
}

fn push_briefing(
    sentences: &mut Vec<String>,
    items: &mut Vec<BriefingItem>,
    code: &str,
    params: &[(&str, &str)],
    text: String,
) {
    sentences.push(text.clone());
    items.push(BriefingItem {
        code: code.to_owned(),
        params: params
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        text,
    });
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AskResponse {
    pub body: String,
    pub citations: Vec<PolicyHit>,
    pub matched: bool,
    pub provider_used: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AskTurn {
    pub question: String,
    pub answer: String,
    pub citations: Vec<PolicyHit>,
    pub asked_at: String,
    pub answered_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfigView {
    pub provider: String,
    pub base_url: Option<String>,
    pub model: String,
    pub api_key_env: String,
    pub updated_at: hragents_core::time::UtcInstant,
    pub updated_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderCheckView {
    pub ok: bool,
    pub code: String,
    pub message: String,
    pub latency_ms: u64,
    pub checked_at: hragents_core::time::UtcInstant,
}

/// The product's own documented rules, as citable sources. These are not
/// guesses: each mirrors a gate or policy the deterministic code enforces.
fn builtin_corpus() -> PolicyCorpus {
    PolicyCorpus::new(vec![
        PolicyDocument {
            slug: "leave-accrual".into(),
            title: "Annual leave policy".into(),
            body: "Employees receive 12 days of annual leave per year. Leave is recorded by HR on the person's behalf; this edition has no employee login. Balances are shown in days; a half day counts as 0.5.".into(),
            effective_from: None,
            owner: Some("HR".into()),
        },
        PolicyDocument {
            slug: "probation".into(),
            title: "Probation and fixed-term contracts".into(),
            body: "The standard probation period is three months, with one extension of up to three months only in writing. A fixed-term contract must state its end date and the reason for the term; expiry reminders are generated 30 days ahead.".into(),
            effective_from: None,
            owner: Some("HR".into()),
        },
        PolicyDocument {
            slug: "gated-rejection".into(),
            title: "Hiring policy: gated rejection".into(),
            body: "A rejection at or above the merit floor is a gated decision: it needs an authenticated HR operator, a reason of at least 10 characters, and a fresh password. The audit chain stores the operator, reason, and payload hash. Never reject automatically.".into(),
            effective_from: None,
            owner: Some("HR".into()),
        },
        PolicyDocument {
            slug: "payroll-signoff".into(),
            title: "Payroll runbook: pre-flight and sign-off".into(),
            body: "Payroll needs seven verified statutory tables (BPJS Kesehatan, JHT, JP, JKK, JKM, PPh 21 TER, PTKP), a complete payroll profile for each employee, and no blocking anomalies. Sign-off requires a fresh password and freezes the run. The app never executes a payment; it exports a review packet.".into(),
            effective_from: None,
            owner: Some("Finance".into()),
        },
        PolicyDocument {
            slug: "consent-erasure".into(),
            title: "Data governance: consent and erasure".into(),
            body: "Withdrawing consent stops processing immediately: scoring, messaging, and offers are blocked, and the withdrawal is audited. Erasure is a separate gated action: approval and execution are both named, retention holds block it, and audit rows plus statutory payroll records survive.".into(),
            effective_from: None,
            owner: Some("HR".into()),
        },
    ])
}

const ASK_SYSTEM: &str = "You paraphrase a company policy answer for an HR operator. \
Reply with plain prose only, no new facts, no decisions, no instructions to approve, \
reject, send, erase, or pay. Keep every cited source. If the input says no source \
was found, say so and stop.";

impl AppService {
    fn try_provider_paraphrase(
        &self,
        question: &str,
        deterministic_body: &str,
    ) -> Option<(String, String, String)> {
        let config = self.stored_provider_config().ok().flatten()?;
        let client = hragents_agents::provider::RigLlmClient::new(config.clone()).ok()?;
        use hragents_agents::provider::LlmClient;
        let user = format!("Question: {question}\nDraft answer: {deterministic_body}");
        let reply = client.complete(ASK_SYSTEM, &user).ok()?;
        let trimmed = reply.trim();
        if trimmed.is_empty() || trimmed.len() > 2_000 {
            return None;
        }
        Some((trimmed.to_owned(), config.provider, config.model))
    }
}

impl AppService {
    /// Ranked shortlist for one job: evaluated applications first by overall
    /// score, unevaluated last, stable id tiebreak. Flags (e.g. high sigma)
    /// travel with the row so HR sees why a score needs a second look.
    pub fn rank_applications(&self, job_id: JobId) -> AppResult<Vec<RankedApplication>> {
        self.require_session_pub()?;
        // Fail closed on unknown jobs: an empty ranking for a job that does
        // not exist would look like "no applicants".
        let _ = self.store().job(job_id)?;
        let candidates = self.store().list_candidates()?;
        let names: BTreeMap<String, String> = candidates
            .into_iter()
            .map(|candidate| (candidate.id.to_string(), candidate.full_name))
            .collect();
        let mut ranked: Vec<RankedApplication> = Vec::new();
        for application in self.store().list_applications(Some(job_id))? {
            let evaluation = self.store().evaluation_for(application.id)?;
            let (overall_bp, sigma_bp, flags, has_evaluation) = match evaluation {
                Some(evaluation) => (
                    Some(evaluation.overall_bp),
                    Some(evaluation.sigma_bp),
                    evaluation.flags.clone(),
                    true,
                ),
                None => (None, None, Vec::new(), false),
            };
            ranked.push(RankedApplication {
                application_id: application.id.to_string(),
                candidate_name: names
                    .get(&application.candidate_id.to_string())
                    .cloned()
                    .unwrap_or_else(|| "Unknown candidate".into()),
                stage: format!("{:?}", application.stage).to_lowercase(),
                overall_bp,
                sigma_bp,
                flags,
                has_evaluation,
            });
        }
        ranked.sort_by(|a, b| {
            b.has_evaluation
                .cmp(&a.has_evaluation)
                .then_with(|| b.overall_bp.cmp(&a.overall_bp))
                .then_with(|| a.application_id.cmp(&b.application_id))
        });
        Ok(ranked)
    }

    /// Plain-words payroll pre-flight: counts plus one sentence per anomaly.
    /// `ready` is true only when no blocking (error-severity) anomaly remains.
    /// Read-only; sign-off stays the gated operation.
    pub fn payroll_readiness(&self, run_id: PayrollRunId) -> AppResult<PayrollReadiness> {
        self.require_session_pub()?;
        let run = self.store().payroll_run(run_id)?;
        let mut blocking = 0_usize;
        let mut warnings = 0_usize;
        let mut sentences = Vec::new();
        for anomaly in &run.anomalies {
            match anomaly.severity {
                Severity::Error => {
                    blocking += 1;
                    sentences.push(format!("Must fix: {} — {}", anomaly.code, anomaly.detail));
                }
                Severity::Warning => {
                    warnings += 1;
                    sentences.push(format!("Check: {} — {}", anomaly.code, anomaly.detail));
                }
                Severity::Info => {
                    sentences.push(format!("Note: {} — {}", anomaly.code, anomaly.detail));
                }
            }
        }
        sentences.push(format!(
            "{} people, net {}.",
            run.totals.employees, run.totals.net
        ));
        let reviews = self.review_issues_for_run(&run)?;
        for issue in &reviews {
            sentences.push(format!(
                "Review required: {}{}.",
                issue.label,
                issue
                    .detail
                    .as_deref()
                    .map(|detail| format!(" — {detail}"))
                    .unwrap_or_default()
            ));
        }
        let ready = blocking == 0 && reviews.is_empty();
        Ok(PayrollReadiness {
            run_id: run.id.to_string(),
            blocking: blocking + reviews.len(),
            warnings,
            lines: run.lines.len(),
            ready,
            sentences,
            reviews,
        })
    }

    /// Attendance findings for one month: late days, overtime days, and the
    /// absent-day count, each as a plain sentence. Leave-approved absences are
    /// not subtracted here; the caller owns that data.
    pub fn attendance_findings(
        &self,
        employee_id: EmployeeId,
        year: i32,
        month: u32,
    ) -> AppResult<Vec<AttendanceFinding>> {
        self.require_session_pub()?;
        let _ = self.store().employee(employee_id)?;
        let shifts = self.store().list_shifts()?;
        let Some(shift) = shifts.into_iter().next() else {
            return Ok(vec![AttendanceFinding {
                kind: "no_shift".into(),
                date: None,
                detail: "No shift is defined yet, so lateness and overtime cannot be measured. Create a shift first.".into(),
            }]);
        };
        let month_start =
            BusinessDate::parse(&format!("{year:04}-{month:02}-01")).map_err(|_| {
                AppError::Domain(hragents_core::error::DomainError::validation(
                    "E_MONTH",
                    "month must be 1..=12",
                ))
            })?;
        let calendar = self.work_calendar()?;
        let end = month_start.add_days(31);
        let checkins = self.store().list_checkins(&employee_id, month_start, end)?;
        let mut per_day: BTreeMap<BusinessDate, (i64, i64)> = BTreeMap::new();
        for checkin in checkins
            .iter()
            .filter(|checkin| calendar.is_workday(checkin.date))
        {
            per_day
                .entry(checkin.date)
                .and_modify(|slot| {
                    slot.0 = slot.0.min(checkin.in_minute);
                    slot.1 = slot.1.max(checkin.out_minute);
                })
                .or_insert((checkin.in_minute, checkin.out_minute));
        }
        let mut findings = Vec::new();
        for (date, (in_minute, out_minute)) in &per_day {
            let late = shift.late_minutes(*in_minute);
            if late > 0 {
                findings.push(AttendanceFinding {
                    kind: "late".into(),
                    date: Some(date.to_string()),
                    detail: format!("{late} minutes late on {date}."),
                });
            }
            let overtime = shift.overtime_minutes(*out_minute);
            if overtime > 0 {
                findings.push(AttendanceFinding {
                    kind: "overtime".into(),
                    date: Some(date.to_string()),
                    detail: format!("{overtime} minutes overtime on {date}."),
                });
            }
        }
        let workdays = calendar.working_days_in_month(month_start);
        let absent = workdays.saturating_sub(per_day.len() as u32);
        if absent > 0 {
            findings.push(AttendanceFinding {
                kind: "absent".into(),
                date: None,
                detail: format!(
                    "{absent} of {workdays} workdays have no check-in this month; approved leave is not subtracted."
                ),
            });
        }
        if findings.is_empty() {
            findings.push(AttendanceFinding {
                kind: "clean".into(),
                date: None,
                detail: "Full attendance: every workday has a check-in, no lateness, no overtime."
                    .into(),
            });
        }
        Ok(findings)
    }

    /// Document health: expiring soon plus overdue requests. Read-only; the
    /// verify and sweep operations stay gated.
    pub fn document_health(&self) -> AppResult<DocumentHealth> {
        self.require_session_pub()?;
        let limit = BusinessDate::today().add_days(30);
        let mut expiring: Vec<String> = self
            .store()
            .expiring_documents(limit)?
            .into_iter()
            .map(|(document, _owner)| {
                format!(
                    "{} expires on {}.",
                    document.filename,
                    document
                        .expires_on
                        .map_or("an unknown date".into(), |date| date.to_string())
                )
            })
            .collect();
        expiring.sort();
        expiring.truncate(50);
        let today = BusinessDate::today();
        let mut overdue_requests: Vec<String> = self
            .store()
            .list_document_requests(None)?
            .into_iter()
            .filter(|request| {
                request.status == hragents_core::documents::DocumentRequestStatus::Requested
                    && request.due_on.is_some_and(|due| due < today)
            })
            .map(|request| {
                format!(
                    "{} requested for {} is overdue (due {}).",
                    request.document_type,
                    request.employee_id,
                    request.due_on.map_or("?".into(), |due| due.to_string())
                )
            })
            .collect();
        overdue_requests.sort();
        overdue_requests.truncate(50);
        Ok(DocumentHealth {
            expiring,
            overdue_requests,
        })
    }

    /// One deterministic morning list: approvals, reminders, outbox, drafts,
    /// expiring documents. Sentences only; acting stays with the operator.
    pub fn daily_briefing(&self) -> AppResult<DailyBriefing> {
        self.require_session_pub()?;
        let mut sentences = Vec::new();
        let mut items = Vec::new();
        let approvals = self.store().list_approvals(true)?;
        let urgent = approvals
            .iter()
            .filter(|approval| approval.priority == hragents_core::approvals::Priority::Urgent)
            .count();
        push_briefing(
            &mut sentences,
            &mut items,
            "approvals_open",
            &[
                ("count", &approvals.len().to_string()),
                ("urgent", &urgent.to_string()),
            ],
            format!(
                "{} open approvals{}.",
                approvals.len(),
                if urgent > 0 {
                    format!(", {urgent} urgent")
                } else {
                    String::new()
                }
            ),
        );
        let outbox = self.store().list_messages(None)?;
        let queued = outbox
            .iter()
            .filter(|message| message.status == hragents_core::hiring_comms::MessageStatus::Queued)
            .count();
        if queued > 0 {
            push_briefing(
                &mut sentences,
                &mut items,
                "messages_queued",
                &[("count", &queued.to_string())],
                format!("{queued} messages are queued and waiting for you to send."),
            );
        }
        let drafts = self
            .store()
            .list_payroll_runs()?
            .into_iter()
            .filter(|run| run.status == hragents_core::payroll::RunStatus::Computed)
            .count();
        if drafts > 0 {
            push_briefing(
                &mut sentences,
                &mut items,
                "payroll_awaiting_signoff",
                &[("count", &drafts.to_string())],
                format!("{drafts} payroll runs are computed and awaiting sign-off."),
            );
        }
        let health = self.document_health()?;
        if !health.expiring.is_empty() {
            push_briefing(
                &mut sentences,
                &mut items,
                "documents_expiring",
                &[("count", &health.expiring.len().to_string())],
                format!("{} documents expire within 30 days.", health.expiring.len()),
            );
        }
        if !health.overdue_requests.is_empty() {
            push_briefing(
                &mut sentences,
                &mut items,
                "document_requests_overdue",
                &[("count", &health.overdue_requests.len().to_string())],
                format!(
                    "{} document requests are overdue.",
                    health.overdue_requests.len()
                ),
            );
        }
        if sentences.len() == 1 {
            push_briefing(
                &mut sentences,
                &mut items,
                "nothing_else",
                &[],
                "Nothing else needs attention.".into(),
            );
        }
        Ok(DailyBriefing { sentences, items })
    }

    /// A small read-only records tool for the assistant. It answers only
    /// questions whose shape is unambiguous and cites the local records it
    /// read; it never writes, decides, or sends.
    fn answer_from_records(&self, question: &str) -> AppResult<Option<(String, Vec<PolicyHit>)>> {
        let q = question.to_lowercase();
        let records_hit = || {
            vec![PolicyHit {
                slug: "local-records".into(),
                title: "Local HR records".into(),
                excerpt:
                    "Read-only query over this installation's employees, leave, and approvals."
                        .into(),
                score: 10_000,
            }]
        };
        if q.contains("headcount") || (q.contains("how many") && q.contains("employee")) {
            let employees = self.store().list_employees()?;
            let active = employees
                .iter()
                .filter(|employee| {
                    employee.status != hragents_core::people::EmploymentStatus::Exited
                })
                .count();
            let probation = employees
                .iter()
                .filter(|employee| {
                    employee.status == hragents_core::people::EmploymentStatus::Probation
                })
                .count();
            let notice = employees
                .iter()
                .filter(|employee| {
                    employee.status == hragents_core::people::EmploymentStatus::Notice
                })
                .count();
            return Ok(Some((
                format!(
                    "{active} active employee(s): {probation} on probation and {notice} on notice."
                ),
                records_hit(),
            )));
        }
        if q.contains("who")
            && (q.contains("leave") || q.contains("cuti"))
            && (q.contains("today") || q.contains("now") || q.contains("off"))
        {
            let today = BusinessDate::today();
            let employees = self.store().list_employees()?;
            let names: BTreeMap<String, String> = employees
                .into_iter()
                .map(|employee| (employee.id.to_string(), employee.full_name))
                .collect();
            let mut on_leave: Vec<String> = self
                .store()
                .list_leave_requests(Some(hragents_core::leave::LeaveStatus::Approved))?
                .into_iter()
                .filter(|request| request.start_date <= today && request.end_date >= today)
                .map(|request| {
                    names
                        .get(&request.employee_id.to_string())
                        .cloned()
                        .unwrap_or_else(|| request.employee_id.to_string())
                })
                .collect();
            on_leave.sort();
            let body = if on_leave.is_empty() {
                "No approved leave covers today.".to_owned()
            } else {
                format!("On approved leave today: {}.", on_leave.join(", "))
            };
            return Ok(Some((body, records_hit())));
        }
        if q.contains("leave")
            && (q.contains("balance") || q.contains("left") || q.contains("remaining"))
        {
            let employee = self
                .store()
                .list_employees()?
                .into_iter()
                .find(|employee| q.contains(&employee.full_name.to_lowercase()));
            let Some(employee) = employee else {
                return Ok(None);
            };
            let year = BusinessDate::today().year();
            let balances = self.store().list_leave_balances(year)?;
            let mine: Vec<_> = balances
                .into_iter()
                .filter(|balance| balance.employee_id == employee.id)
                .collect();
            if mine.is_empty() {
                return Ok(Some((
                    format!(
                        "No leave entitlement is recorded for {} in {year}.",
                        employee.full_name
                    ),
                    records_hit(),
                )));
            }
            let remaining_x2: i32 = mine
                .iter()
                .map(|balance| {
                    balance.entitled_x2 + balance.adjustment_x2
                        - balance.used_x2
                        - balance.pending_x2
                })
                .sum();
            return Ok(Some((
                format!(
                    "{} has {} leave day(s) remaining across {} type(s) in {year}.",
                    employee.full_name,
                    f64::from(remaining_x2) / 2.0,
                    mine.len()
                ),
                records_hit(),
            )));
        }
        Ok(None)
    }

    /// Policy answers with citations from the built-in rule corpus plus
    /// operator-imported policy documents. Offline by default; when
    /// `OPENCODE_API_KEY` is present, DeepSeek V4.1 Flash (the only live model)
    /// may paraphrase the deterministic draft — citations and the no-match
    /// refusal never change. Never decides, sends, or changes a record.
    pub fn ask_assistant(&mut self, question: &str) -> AppResult<AskResponse> {
        let now = hragents_core::time::UtcInstant::now();
        self.require_session_pub()?;
        if question.chars().count() > 4_000 {
            return Err(AppError::Domain(
                hragents_core::error::DomainError::validation(
                    "E_ASK_LENGTH",
                    "a policy question is limited to 4,000 characters",
                ),
            ));
        }
        if let Some((body, citations)) = self.answer_from_records(question)? {
            self.persist_ask_turn(question, &body, &citations, None, now)?;
            return Ok(AskResponse {
                body,
                citations,
                matched: true,
                provider_used: false,
            });
        }
        let mut corpus = builtin_corpus();
        // Operator library augments the builtin rules; a corrupt row never
        // breaks Ask, it is skipped and the builtin answer still holds.
        if let Ok(docs) = self.store().list_policy_documents() {
            for doc in docs {
                corpus.add(doc);
            }
        }
        let answer = hragents_agents::answer_question(&corpus, question);
        if !answer.matched {
            self.persist_ask_turn(question, &answer.body, &answer.citations, None, now)?;
            return Ok(AskResponse {
                body: answer.body,
                citations: answer.citations,
                matched: false,
                provider_used: false,
            });
        }
        let paraphrased = self.try_provider_paraphrase(question, &answer.body);
        let (body, provider_name, model_name) = match paraphrased {
            Some((body, provider, model)) => (body, Some(provider), Some(model)),
            None => (answer.body, None, None),
        };
        let provider_used = provider_name.is_some();
        let provider_audit = provider_name.as_deref().zip(model_name.as_deref());
        self.persist_ask_turn(question, &body, &answer.citations, provider_audit, now)?;
        Ok(AskResponse {
            body,
            citations: answer.citations,
            matched: true,
            provider_used,
        })
    }

    fn persist_ask_turn(
        &mut self,
        question: &str,
        answer: &str,
        citations: &[PolicyHit],
        provider: Option<(&str, &str)>,
        now: hragents_core::time::UtcInstant,
    ) -> AppResult<()> {
        let provider_used = provider.map(|(name, _)| name);
        let model_used = provider.map(|(_, model)| model);
        let operator_id = self.require_session_pub()?.operator_id.to_string();
        let actor = self.actor()?;
        let citations_json = serde_json::to_value(citations).unwrap_or(serde_json::Value::Null);
        // One default conversation per operator; the UI can list and clear it.
        let existing = self
            .store()
            .list_conversations(&operator_id)?
            .into_iter()
            .next()
            .map(|(id, _, _, _)| id);
        self.store_mut().transact(|tx| {
            let conversation_id = match existing {
                Some(id) => id,
                None => tx.create_conversation("Ask history", "ask", &operator_id, now)?,
            };
            tx.save_chat_message(
                &conversation_id,
                "operator",
                question,
                &serde_json::json!([]),
                None,
                None,
                now,
            )?;
            tx.save_chat_message(
                &conversation_id,
                "assistant",
                answer,
                &citations_json,
                provider_used,
                model_used,
                now,
            )?;
            if let Some((provider, model)) = provider {
                tx.append_audit(
                    &actor,
                    "ask.provider_used",
                    "policy_question",
                    &hragents_core::audit::hex_sha256(question.as_bytes()),
                    serde_json::json!({"provider": provider, "model": model}),
                    now,
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }

    pub fn ask_history(&self) -> AppResult<Vec<AskTurn>> {
        self.require_session_pub()?;
        let operator_id = self.require_session_pub()?.operator_id.to_string();
        let Some((conversation_id, _, _, _)) = self
            .store()
            .list_conversations(&operator_id)?
            .into_iter()
            .next()
        else {
            return Ok(Vec::new());
        };
        let mut turns = Vec::new();
        let mut pending_question: Option<(String, String)> = None;
        for (role, body, citations, created_at) in
            self.store().list_chat_messages(&conversation_id)?
        {
            if role == "operator" {
                pending_question = Some((body, created_at));
            } else if role == "assistant"
                && let Some((question, asked_at)) = pending_question.take()
            {
                turns.push(AskTurn {
                    question,
                    answer: body,
                    citations: serde_json::from_str(&citations).unwrap_or_default(),
                    asked_at,
                    answered_at: created_at,
                });
            }
        }
        Ok(turns)
    }

    pub fn ask_clear(&mut self) -> AppResult<u64> {
        let now = hragents_core::time::UtcInstant::now();
        self.require_active_pub()?;
        let operator_id = self.require_active_pub()?.operator_id.to_string();
        let actor = self.require_active_pub()?.actor();
        let removed = self.store_mut().transact(|tx| {
            let removed = tx.clear_conversations(&operator_id)?;
            tx.append_audit(
                &actor,
                "ask.cleared",
                "ask",
                &operator_id,
                serde_json::json!({"removed_conversations": removed}),
                now,
            )?;
            Ok(removed)
        })?;
        Ok(removed)
    }

    /// Delete Ask messages older than the operator's retention window. The
    /// message delete and its receipt share one transaction.
    pub fn purge_ask_history(&mut self) -> AppResult<u64> {
        self.require_active_pub()?;
        let days = self
            .store()
            .setting("ask.retention_days")?
            .and_then(|value| value.as_u64())
            .unwrap_or(90)
            .clamp(1, 3_650);
        let cutoff = hragents_core::time::UtcInstant::now().millis()
            - i64::try_from(days).unwrap_or(90) * 86_400_000;
        let now = hragents_core::time::UtcInstant::now();
        let actor = self.require_active_pub()?.actor();
        let removed = self.store_mut().transact(|tx| {
            let removed = tx.purge_chat_before(cutoff)?;
            if removed > 0 {
                tx.append_audit(
                    &actor,
                    "ask.retention_purged",
                    "ask",
                    "chat",
                    serde_json::json!({
                        "messages": removed,
                        "retention_days": days,
                    }),
                    now,
                )?;
            }
            Ok(removed)
        })?;
        Ok(removed)
    }

    pub fn provider_config(&self) -> AppResult<Option<ProviderConfigView>> {
        self.require_read()?;
        Ok(self.store().setting("provider.config")?.and_then(|value| {
            if value.is_null() {
                None
            } else {
                serde_json::from_value(value).ok()
            }
        }))
    }

    pub(crate) fn stored_provider_config(
        &self,
    ) -> AppResult<Option<hragents_agents::provider::ProviderConfig>> {
        let Some(value) = self.store().setting("provider.config")? else {
            return Ok(None);
        };
        if value.is_null() {
            return Ok(None);
        }
        let view: ProviderConfigView = serde_json::from_value(value).map_err(|error| {
            AppError::Domain(hragents_core::error::DomainError::validation(
                "E_PROVIDER_CONFIG",
                format!("stored provider configuration is invalid: {error}"),
            ))
        })?;
        Ok(Some(hragents_agents::provider::ProviderConfig {
            provider: view.provider,
            base_url: view.base_url,
            model: view.model,
            api_key_env: view.api_key_env,
        }))
    }

    /// Change or clear the provider. A provider change can export candidate
    /// text, so it requires a fresh password reauthentication and records the
    /// actor. `None` is the offline state.
    pub fn set_provider_config(
        &mut self,
        config: Option<hragents_agents::provider::ProviderConfig>,
        password: &str,
    ) -> AppResult<Option<ProviderConfigView>> {
        self.reauth(password)?;
        let now = hragents_core::time::UtcInstant::now();
        let operator_id = self.require_active_pub()?.operator_id.to_string();
        let actor = self.require_active_pub()?.actor();
        match config {
            Some(config) => {
                config.validate().map_err(|error| {
                    AppError::Domain(hragents_core::error::DomainError::validation(
                        "E_PROVIDER_CONFIG",
                        error.to_string(),
                    ))
                })?;
                let view = ProviderConfigView {
                    provider: config.provider.clone(),
                    base_url: config.base_url.clone(),
                    model: config.model.clone(),
                    api_key_env: config.api_key_env.clone(),
                    updated_at: now,
                    updated_by: operator_id,
                };
                let stored = serde_json::to_value(&view).map_err(|error| {
                    AppError::Domain(hragents_core::error::DomainError::validation(
                        "E_PROVIDER_CONFIG",
                        error.to_string(),
                    ))
                })?;
                self.store_mut().transact(|tx| {
                    tx.set_setting("provider.config", &stored, now)?;
                    tx.set_setting("provider.last_check", &serde_json::Value::Null, now)?;
                    tx.append_audit(
                        &actor,
                        "provider.configured",
                        "provider",
                        &view.provider,
                        serde_json::json!({
                            "provider": view.provider,
                            "model": view.model,
                            "base_url": view.base_url,
                        }),
                        now,
                    )?;
                    Ok(())
                })?;
                Ok(Some(view))
            }
            None => {
                self.store_mut().transact(|tx| {
                    tx.set_setting("provider.config", &serde_json::Value::Null, now)?;
                    tx.set_setting("provider.last_check", &serde_json::Value::Null, now)?;
                    tx.append_audit(
                        &actor,
                        "provider.cleared",
                        "provider",
                        "provider.config",
                        serde_json::json!({}),
                        now,
                    )?;
                    Ok(())
                })?;
                Ok(None)
            }
        }
    }

    pub fn provider_last_check(&self) -> AppResult<Option<ProviderCheckView>> {
        self.require_read()?;
        Ok(self
            .store()
            .setting("provider.last_check")?
            .and_then(|value| serde_json::from_value(value).ok()))
    }

    /// A tiny, non-document request used to prove the configured provider is
    /// reachable. It never sends candidate text. The check is stored with a
    /// redacted error so a key can never land in the settings table.
    pub fn test_provider_connection(&mut self) -> AppResult<ProviderCheckView> {
        self.require_active_pub()?;
        let config = self.stored_provider_config()?.ok_or_else(|| {
            AppError::Domain(hragents_core::error::DomainError::validation(
                "E_PROVIDER_NOT_CONFIGURED",
                "configure a provider before testing the connection",
            ))
        })?;
        let now = hragents_core::time::UtcInstant::now();
        let started = std::time::Instant::now();
        let (ok, code, message) = match config.api_key() {
            Err(error) => (
                false,
                "E_PROVIDER_KEY".into(),
                redact_provider_error(&error.to_string(), ""),
            ),
            Ok(key) => {
                let client = hragents_agents::provider::RigLlmClient::new(config.clone()).map_err(
                    |error| AppError::Agent(format!("provider configuration failed: {error}")),
                )?;
                let (sender, receiver) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    use hragents_agents::provider::LlmClient;
                    let _ = sender.send(
                        client.complete("You are a health check.", "Reply with the word OK."),
                    );
                });
                match receiver.recv_timeout(std::time::Duration::from_secs(10)) {
                    Ok(Ok(reply)) => (
                        true,
                        "OK".into(),
                        redact_provider_error(reply.trim(), &key)
                            .chars()
                            .take(200)
                            .collect(),
                    ),
                    Ok(Err(error)) => (
                        false,
                        "E_PROVIDER_CHECK".into(),
                        redact_provider_error(&error.to_string(), &key),
                    ),
                    Err(_) => (
                        false,
                        "E_PROVIDER_TIMEOUT".into(),
                        "provider did not answer within 10 seconds".into(),
                    ),
                }
            }
        };
        let check = ProviderCheckView {
            ok,
            code,
            message,
            latency_ms: started.elapsed().as_millis() as u64,
            checked_at: now,
        };
        let stored = serde_json::to_value(&check).map_err(|error| {
            AppError::Domain(hragents_core::error::DomainError::validation(
                "E_PROVIDER_CHECK",
                error.to_string(),
            ))
        })?;
        let actor = self.require_active_pub()?.actor();
        self.store_mut().transact(|tx| {
            tx.set_setting("provider.last_check", &stored, now)?;
            tx.append_audit(
                &actor,
                "provider.tested",
                "provider",
                &config.provider,
                serde_json::json!({
                    "ok": check.ok,
                    "code": check.code,
                    "latency_ms": check.latency_ms,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(check)
    }
}

fn redact_provider_error(message: &str, key: &str) -> String {
    let mut text = if key.is_empty() {
        message.to_owned()
    } else {
        message.replace(key, "[redacted]")
    };
    if text.chars().count() > 500 {
        text = text.chars().take(500).collect();
    }
    text
}
