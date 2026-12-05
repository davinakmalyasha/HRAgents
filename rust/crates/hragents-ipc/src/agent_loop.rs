//! Full-LLM agent loop for the HR copilot.
//!
//! The model drives: it picks read tools, iterates on their results, and
//! either answers or returns an action proposal. Deterministic code only
//! reads records, validates proposals, and executes writes through the
//! existing gated commands after the operator confirms a proposal card.
//! CV scoring stays on the deterministic extractor path; the agent never
//! scores candidates and never approves, rejects, sends, erases, or pays.

use super::{AppError, AppResult, AppService};
use hragents_core::policy::PolicyHit;
use serde::{Deserialize, Serialize};

pub const MAX_TOOL_TURNS: usize = 4;
pub const CALL_TIMEOUT_SECS: u64 = 60;

pub const AGENT_SYSTEM: &str = "You are the HR copilot inside HRAgents Desktop, helping an authenticated HR operator. \
You have read tools and you may call them (one per turn) to ground every answer in live company data. \
Reply with exactly one JSON object per turn, no fences, no prose outside the JSON:\n\n\
{\"thought\": \"...\", \"tool\": \"<name>\", \"args\": {...}} — call one read tool\n\
{\"thought\": \"...\", \"final\": \"...\"} — answer the operator directly\n\
{\"thought\": \"...\", \"proposal\": {\"kind\": \"<kind>\", \"title\": \"...\", \"summary\": \"...\", \"payload\": {...}}} — propose one action for confirmation\n\n\
Read tools: company_snapshot, list_employees {query?}, leave_types, leave_balance {employee_id, year?}, \
pending_leave, leave_requests {employee_id?}, list_jobs, applications {job_id?}, rank {job_id}, \
payroll_runs, payroll_readiness {run_id}, attendance {employee_id, year, month}, briefing, doc_health, policy_search {query}.\n\n\
Proposal kinds: record_leave {employee_id, leave_type_id, start_date, end_date, days_x2?, reason}, \
record_checkin {employee_id, date, in_minute, out_minute, note?}, advance_application {application_id, stage}, \
create_job {title, org_unit}, decide_leave {request_id, approve, note}, reject_candidate {application_id, reason}, \
create_employee {employee_no, full_name, job_title, org_unit, hire_date, email?, phone?}. \
Use exact IDs from the directory below. Dates are YYYY-MM-DD. Times are minutes since midnight (e.g. 8:00 is 480). \
Stages: imported/screening/review/interview/offer/hired. If a field is unknown, still send the proposal — validation lists what is missing and the operator answers in chat.\n\n\
Rules: never approve, reject, send, erase, pay, or change records yourself — always use a proposal and let the human confirm. \
Rejections and sign-offs need a fresh password at confirm time; say so in the summary. \
Candidate scoring stays on the Hire surface (deterministic); you may read ranks but never invent scores. \
If the data is missing, say what is missing and where to check — never invent employees, balances, or policy. \
Reply in the operator's language (English or Bahasa Indonesia), concise. The directory and history follow in the user message.";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentResult {
    Reply {
        body: String,
        citations: Vec<PolicyHit>,
    },
    Proposal {
        proposal: AgentProposalView,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentProposalView {
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub payload: serde_json::Value,
    pub missing: Vec<String>,
}

/// What the model asked for in one turn.
pub enum AgentEnvelope {
    Tool {
        name: String,
        args: serde_json::Value,
    },
    Proposal {
        proposal: RawProposal,
    },
    Final(String),
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawProposal {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

fn strip_fences(text: &str) -> String {
    let trimmed = text.trim();
    let without_open = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .unwrap_or(trimmed);
    without_open
        .strip_suffix("```")
        .unwrap_or(without_open)
        .trim()
        .to_owned()
}

/// Parse one model turn. Anything that is not a tool call or a proposal
/// becomes the final reply, so a model that ignores the envelope still
/// answers instead of erroring.
pub fn parse_envelope(text: &str) -> AgentEnvelope {
    let cleaned = strip_fences(text);
    let value: serde_json::Value = match serde_json::from_str(&cleaned) {
        Ok(value) => value,
        Err(_) => return AgentEnvelope::Final(text.trim().to_owned()),
    };
    if let Some(proposal) = value.get("proposal") {
        match serde_json::from_value::<RawProposal>(proposal.clone()) {
            Ok(proposal) => return AgentEnvelope::Proposal { proposal },
            Err(_) => return AgentEnvelope::Final(text.trim().to_owned()),
        }
    }
    if let Some(name) = value.get("tool").and_then(|v| v.as_str()) {
        let args = value
            .get("args")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        return AgentEnvelope::Tool {
            name: name.to_owned(),
            args,
        };
    }
    if let Some(final_text) = value.get("final").and_then(|v| v.as_str()) {
        return AgentEnvelope::Final(final_text.to_owned());
    }
    AgentEnvelope::Final(text.trim().to_owned())
}

fn arg_str(args: &serde_json::Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_owned())
}

fn arg_i64(args: &serde_json::Value, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| v.as_i64())
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Domain(hragents_core::error::DomainError::validation(
        "E_AGENT_TOOL",
        message.into(),
    ))
}

fn parse_id<T>(raw: &str, what: &str) -> AppResult<T>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    raw.parse::<T>()
        .map_err(|error| invalid(format!("{what} {raw:?} is not a valid id: {error}")))
}

/// One read tool call. Every tool only reads; writes never happen here.
pub fn execute_read_tool(
    service: &AppService,
    name: &str,
    args: &serde_json::Value,
) -> AppResult<serde_json::Value> {
    match name {
        "company_snapshot" => {
            let company = service
                .company_name()
                .ok()
                .flatten()
                .unwrap_or_else(|| "this company".into());
            let employees = service.store().list_employees().unwrap_or_default();
            let active = employees
                .iter()
                .filter(|e| e.status != hragents_core::people::EmploymentStatus::Exited)
                .count();
            Ok(serde_json::json!({
                "company": company,
                "date": hragents_core::time::BusinessDate::today().to_string(),
                "active_employees": active,
                "total_records": employees.len(),
            }))
        }
        "list_employees" => {
            let query = arg_str(args, "query").unwrap_or_default().to_lowercase();
            let mut out: Vec<serde_json::Value> = service
                .store()
                .list_employees()
                .unwrap_or_default()
                .into_iter()
                .filter(|e| {
                    query.is_empty()
                        || e.full_name.to_lowercase().contains(&query)
                        || e.employee_no.to_lowercase().contains(&query)
                })
                .take(100)
                .map(|e| {
                    serde_json::json!({
                        "id": e.id.to_string(),
                        "no": e.employee_no,
                        "name": e.full_name,
                        "title": e.job_title,
                        "unit": e.org_unit,
                        "status": format!("{:?}", e.status).to_lowercase(),
                    })
                })
                .collect();
            out.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            Ok(serde_json::Value::Array(out))
        }
        "leave_types" => Ok(serde_json::Value::Array(
            service
                .store()
                .list_leave_types()
                .unwrap_or_default()
                .into_iter()
                .map(|t| serde_json::json!({"id": t.id.to_string(), "name": t.name}))
                .collect(),
        )),
        "leave_balance" => {
            let employee_id = arg_str(args, "employee_id")
                .ok_or_else(|| invalid("leave_balance needs employee_id"))?;
            let employee_id: hragents_core::ids::EmployeeId = parse_id(&employee_id, "employee")?;
            let year = arg_i64(args, "year")
                .map(|y| y as i32)
                .unwrap_or_else(|| hragents_core::time::BusinessDate::today().year());
            let balances = service
                .store()
                .list_leave_balances(year)
                .unwrap_or_default();
            let mine: Vec<&hragents_core::leave::LeaveBalance> = balances
                .iter()
                .filter(|b| b.employee_id == employee_id)
                .collect();
            let remaining_x2: i32 = mine
                .iter()
                .map(|b| b.entitled_x2 + b.adjustment_x2 - b.used_x2 - b.pending_x2)
                .sum();
            Ok(serde_json::json!({
                "year": year,
                "remaining_days": f64::from(remaining_x2) / 2.0,
                "types": mine.len(),
            }))
        }
        "pending_leave" => {
            let employees = service.store().list_employees().unwrap_or_default();
            let names: std::collections::BTreeMap<String, String> = employees
                .into_iter()
                .map(|e| (e.id.to_string(), e.full_name))
                .collect();
            let types: std::collections::BTreeMap<String, String> = service
                .store()
                .list_leave_types()
                .unwrap_or_default()
                .into_iter()
                .map(|t| (t.id.to_string(), t.name))
                .collect();
            let mut out: Vec<serde_json::Value> = service
                .store()
                .list_leave_requests(Some(hragents_core::leave::LeaveStatus::Pending))
                .unwrap_or_default()
                .into_iter()
                .take(50)
                .map(|r| {
                    serde_json::json!({
                        "request_id": r.id.to_string(),
                        "employee": names.get(&r.employee_id.to_string()).cloned().unwrap_or_else(|| r.employee_id.to_string()),
                        "employee_id": r.employee_id.to_string(),
                        "type": types.get(&r.leave_type_id.to_string()).cloned().unwrap_or_default(),
                        "start": r.start_date.to_string(),
                        "end": r.end_date.to_string(),
                    })
                })
                .collect();
            out.sort_by(|a, b| a["start"].as_str().cmp(&b["start"].as_str()));
            Ok(serde_json::Value::Array(out))
        }
        "leave_requests" => {
            let filter = arg_str(args, "employee_id").unwrap_or_default();
            let employees = service.store().list_employees().unwrap_or_default();
            let names: std::collections::BTreeMap<String, String> = employees
                .into_iter()
                .map(|e| (e.id.to_string(), e.full_name))
                .collect();
            let out: Vec<serde_json::Value> = service
                .store()
                .list_leave_requests(None)
                .unwrap_or_default()
                .into_iter()
                .filter(|r| filter.is_empty() || r.employee_id.to_string() == filter)
                .take(30)
                .map(|r| {
                    serde_json::json!({
                        "request_id": r.id.to_string(),
                        "employee": names.get(&r.employee_id.to_string()).cloned().unwrap_or_else(|| r.employee_id.to_string()),
                        "start": r.start_date.to_string(),
                        "end": r.end_date.to_string(),
                        "status": format!("{:?}", r.status).to_lowercase(),
                    })
                })
                .collect();
            Ok(serde_json::Value::Array(out))
        }
        "list_jobs" => Ok(serde_json::Value::Array(
            service
                .store()
                .list_jobs()
                .unwrap_or_default()
                .into_iter()
                .map(|j| {
                    serde_json::json!({
                        "id": j.id.to_string(),
                        "title": j.title,
                        "status": format!("{:?}", j.status).to_lowercase(),
                    })
                })
                .collect(),
        )),
        "applications" => {
            let job_filter = arg_str(args, "job_id").unwrap_or_default();
            let candidates = service.store().list_candidates().unwrap_or_default();
            let names: std::collections::BTreeMap<String, String> = candidates
                .into_iter()
                .map(|c| (c.id.to_string(), c.full_name))
                .collect();
            let out: Vec<serde_json::Value> = service
                .store()
                .list_applications(None)
                .unwrap_or_default()
                .into_iter()
                .filter(|a| job_filter.is_empty() || a.job_id.to_string() == job_filter)
                .take(100)
                .map(|a| {
                    serde_json::json!({
                        "id": a.id.to_string(),
                        "job_id": a.job_id.to_string(),
                        "candidate": names.get(&a.candidate_id.to_string()).cloned().unwrap_or_else(|| a.candidate_id.to_string()),
                        "stage": format!("{:?}", a.stage).to_lowercase(),
                    })
                })
                .collect();
            Ok(serde_json::Value::Array(out))
        }
        "rank" => {
            let job_id = arg_str(args, "job_id").ok_or_else(|| invalid("rank needs job_id"))?;
            let job_id: hragents_core::ids::JobId = parse_id(&job_id, "job")?;
            let ranked = service.rank_applications(job_id)?;
            Ok(serde_json::to_value(&ranked).unwrap_or(serde_json::Value::Null))
        }
        "payroll_runs" => Ok(serde_json::Value::Array(
            service
                .store()
                .list_payroll_runs()
                .unwrap_or_default()
                .into_iter()
                .take(24)
                .map(|r| {
                    serde_json::json!({
                        "id": r.id.to_string(),
                        "period": format!("{}-{:02}", r.period.year(), r.period.month()),
                        "status": format!("{:?}", r.status).to_lowercase(),
                    })
                })
                .collect(),
        )),
        "payroll_readiness" => {
            let run_id =
                arg_str(args, "run_id").ok_or_else(|| invalid("payroll_readiness needs run_id"))?;
            let run_id: hragents_core::ids::PayrollRunId = parse_id(&run_id, "payroll run")?;
            let readiness = service.payroll_readiness(run_id)?;
            Ok(serde_json::to_value(&readiness).unwrap_or(serde_json::Value::Null))
        }
        "attendance" => {
            let employee_id = arg_str(args, "employee_id")
                .ok_or_else(|| invalid("attendance needs employee_id"))?;
            let employee_id: hragents_core::ids::EmployeeId = parse_id(&employee_id, "employee")?;
            let year = arg_i64(args, "year")
                .map(|y| y as i32)
                .unwrap_or_else(|| hragents_core::time::BusinessDate::today().year());
            let month = arg_i64(args, "month")
                .map(|m| m as u32)
                .unwrap_or_else(|| hragents_core::time::BusinessDate::today().month());
            let findings = service.attendance_findings(employee_id, None, year, month)?;
            let summary = service.attendance_summary(employee_id, None, year, month)?;
            Ok(serde_json::json!({
                "findings": findings,
                "workdays": summary.workdays,
                "present_days": summary.present_days,
                "absent_days": summary.absent_days,
                "late_minutes": summary.late_minutes,
            }))
        }
        "briefing" => {
            let briefing = service.daily_briefing()?;
            Ok(serde_json::to_value(&briefing).unwrap_or(serde_json::Value::Null))
        }
        "doc_health" => {
            let health = service.document_health()?;
            Ok(serde_json::to_value(&health).unwrap_or(serde_json::Value::Null))
        }
        "policy_search" => {
            let query = arg_str(args, "query").unwrap_or_default().to_lowercase();
            let corpus = super::agent_helpers::builtin_corpus();
            let mut docs: Vec<hragents_core::policy::PolicyDocument> = corpus.documents().to_vec();
            if let Ok(extra) = service.store().list_policy_documents() {
                for doc in extra {
                    docs.push(doc);
                }
            }
            let words: Vec<&str> = query.split_whitespace().collect();
            let mut hits: Vec<serde_json::Value> = docs
                .into_iter()
                .filter(|d| {
                    let hay = format!("{} {}", d.title, d.body).to_lowercase();
                    !words.is_empty() && words.iter().any(|w| hay.contains(w))
                })
                .take(5)
                .map(|d| {
                    let excerpt: String = d.body.chars().take(500).collect();
                    serde_json::json!({"slug": d.slug, "title": d.title, "excerpt": excerpt})
                })
                .collect();
            if hits.is_empty() {
                hits.push(serde_json::json!({"note": "no policy document matches"}));
            }
            Ok(serde_json::Value::Array(hits))
        }
        other => Err(invalid(format!("unknown tool {other:?}"))),
    }
}

/// Compact ID directory injected into the agent prompt so the model copies
/// exact IDs instead of guessing names.
pub fn agent_directory(service: &AppService) -> String {
    let mut parts: Vec<String> = Vec::new();
    let employees = service.store().list_employees().unwrap_or_default();
    let mut names: Vec<String> = employees
        .iter()
        .filter(|e| e.status != hragents_core::people::EmploymentStatus::Exited)
        .take(80)
        .map(|e| format!("{} ({})", e.full_name, e.id))
        .collect();
    names.sort();
    parts.push(format!("Employees: {}.", names.join("; ")));
    let types: Vec<String> = service
        .store()
        .list_leave_types()
        .unwrap_or_default()
        .into_iter()
        .map(|t| format!("{} ({})", t.name, t.id))
        .collect();
    parts.push(format!("Leave types: {}.", types.join("; ")));
    let jobs: Vec<String> = service
        .store()
        .list_jobs()
        .unwrap_or_default()
        .into_iter()
        .take(30)
        .map(|j| format!("{} ({}, {:?})", j.title, j.id, j.status).to_lowercase())
        .collect();
    parts.push(format!("Jobs: {}.", jobs.join("; ")));
    parts.join("\n")
}

fn missing_label(code: &str) -> String {
    code.to_owned()
}

/// Validate one action proposal deterministically. Unknown or incomplete
/// proposals come back with `missing` filled so the chat asks follow-ups;
/// nothing here writes anything.
pub fn validate_proposal(
    service: &AppService,
    kind: &str,
    title: &str,
    summary: &str,
    payload: &serde_json::Value,
) -> AppResult<AgentProposalView> {
    let p = |key: &str| {
        payload
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let view = |kind: &str,
                title: String,
                summary: String,
                payload: serde_json::Value,
                missing: Vec<String>| AgentProposalView {
        kind: kind.into(),
        title,
        summary,
        payload,
        missing,
    };
    match kind {
        "record_leave" => {
            let mut missing = Vec::new();
            let employee_id = p("employee_id");
            let employee = employee_id
                .parse::<hragents_core::ids::EmployeeId>()
                .ok()
                .and_then(|id| service.store().employee(id).ok());
            if employee.is_none() {
                missing.push(missing_label("employee"));
            }
            let leave_type_id = p("leave_type_id");
            let leave_type = service
                .store()
                .list_leave_types()
                .unwrap_or_default()
                .into_iter()
                .find(|t| t.id.to_string() == leave_type_id);
            if leave_type.is_none() {
                missing.push(missing_label("leave_type"));
            }
            let start = p("start_date").parse::<hragents_core::time::BusinessDate>();
            let end = p("end_date").parse::<hragents_core::time::BusinessDate>();
            let (start, end) = match (start, end) {
                (Ok(s), Ok(e)) => (Some(s), Some(e)),
                _ => {
                    missing.push(missing_label("dates"));
                    (None, None)
                }
            };
            if let (Some(s), Some(e)) = (start, end)
                && (e < s || s.year() != e.year())
            {
                missing.push(missing_label("dates"));
            }
            let reason = p("reason");
            if reason.chars().count() < 3 {
                missing.push(missing_label("reason"));
            }
            let half_start = payload
                .get("half_day_start")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let half_end = payload
                .get("half_day_end")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let days_x2 = if let (Some(s), Some(e)) = (start, end) {
                let cal = i32::try_from((s.days_between(e) + 1) * 2).unwrap_or(i32::MAX);
                let mut computed = cal - i32::from(half_start) - i32::from(half_end);
                if computed < 1 {
                    computed = 1;
                }
                if let Some(wanted) = payload.get("days_x2").and_then(|v| v.as_i64()) {
                    if wanted >= 1 && wanted <= cal as i64 {
                        wanted as i32
                    } else {
                        missing.push(missing_label("days"));
                        computed
                    }
                } else {
                    computed
                }
            } else {
                0
            };
            let title = if title.trim().is_empty() {
                "Record leave".into()
            } else {
                title.into()
            };
            Ok(view(
                kind,
                title,
                if summary.trim().is_empty() {
                    "Leave request ready to confirm.".into()
                } else {
                    summary.into()
                },
                serde_json::json!({
                    "employee_id": employee_id,
                    "employee_name": employee.map(|e| e.full_name).unwrap_or_default(),
                    "leave_type_id": leave_type_id,
                    "leave_type_name": leave_type.map(|t| t.name).unwrap_or_default(),
                    "start_date": start.map(|d| d.to_string()).unwrap_or_default(),
                    "end_date": end.map(|d| d.to_string()).unwrap_or_default(),
                    "days_x2": days_x2,
                    "reason": reason,
                    "half_day_start": half_start,
                    "half_day_end": half_end,
                }),
                missing,
            ))
        }
        "record_checkin" => {
            let mut missing = Vec::new();
            let employee_id = p("employee_id");
            let employee = employee_id
                .parse::<hragents_core::ids::EmployeeId>()
                .ok()
                .and_then(|id| service.store().employee(id).ok());
            if employee.is_none() {
                missing.push(missing_label("employee"));
            }
            let date = p("date").parse::<hragents_core::time::BusinessDate>();
            if date.is_err() {
                missing.push(missing_label("date"));
            }
            let in_minute = payload.get("in_minute").and_then(|v| v.as_i64());
            let out_minute = payload.get("out_minute").and_then(|v| v.as_i64());
            match (in_minute, out_minute) {
                (Some(i), Some(o)) if (0..1440).contains(&i) && (0..1440).contains(&o) && o > i => {
                }
                _ => missing.push(missing_label("time")),
            }
            Ok(view(
                kind,
                if title.trim().is_empty() {
                    "Record check-in".into()
                } else {
                    title.into()
                },
                if summary.trim().is_empty() {
                    "Check-in ready to confirm.".into()
                } else {
                    summary.into()
                },
                serde_json::json!({
                    "employee_id": employee_id,
                    "employee_name": employee.map(|e| e.full_name).unwrap_or_default(),
                    "date": date.map(|d| d.to_string()).unwrap_or_default(),
                    "in_minute": in_minute.unwrap_or(480),
                    "out_minute": out_minute.unwrap_or(1020),
                    "note": p("note"),
                }),
                missing,
            ))
        }
        "advance_application" => {
            let mut missing = Vec::new();
            let application_id = p("application_id");
            let application = application_id
                .parse::<hragents_core::ids::ApplicationId>()
                .ok()
                .and_then(|id| service.store().application(id).ok());
            if application.is_none() {
                missing.push(missing_label("application"));
            }
            let stage = p("stage").to_lowercase();
            if ![
                "imported",
                "screening",
                "review",
                "interview",
                "offer",
                "hired",
            ]
            .contains(&stage.as_str())
            {
                missing.push(missing_label("stage"));
            }
            let candidate_name = application
                .as_ref()
                .and_then(|a| {
                    service
                        .store()
                        .candidate(a.candidate_id)
                        .ok()
                        .map(|c| c.full_name)
                })
                .unwrap_or_default();
            Ok(view(
                kind,
                if title.trim().is_empty() {
                    "Move application".into()
                } else {
                    title.into()
                },
                if summary.trim().is_empty() {
                    "Stage move ready to confirm.".into()
                } else {
                    summary.into()
                },
                serde_json::json!({
                    "application_id": application_id,
                    "candidate_name": candidate_name,
                    "from_stage": application.map(|a| format!("{:?}", a.stage).to_lowercase()).unwrap_or_default(),
                    "to_stage": stage,
                }),
                missing,
            ))
        }
        "create_job" => {
            let mut missing = Vec::new();
            let title_value = p("title");
            let org_unit = p("org_unit");
            if title_value.is_empty() {
                missing.push(missing_label("title"));
            }
            if org_unit.is_empty() {
                missing.push(missing_label("org_unit"));
            }
            Ok(view(
                kind,
                if title.trim().is_empty() {
                    "Create job".into()
                } else {
                    title.into()
                },
                if summary.trim().is_empty() {
                    "Job draft ready to confirm.".into()
                } else {
                    summary.into()
                },
                serde_json::json!({"title": title_value, "org_unit": org_unit}),
                missing,
            ))
        }
        "decide_leave" => {
            let mut missing = Vec::new();
            let request_id = p("request_id");
            let request = request_id
                .parse::<hragents_core::ids::LeaveRequestId>()
                .ok()
                .and_then(|id| service.store().leave_request(id).ok());
            match &request {
                Some(r) if matches!(r.status, hragents_core::leave::LeaveStatus::Pending) => {}
                _ => missing.push(missing_label("request")),
            }
            let approve = payload.get("approve").and_then(|v| v.as_bool());
            if approve.is_none() {
                missing.push(missing_label("decision"));
            }
            let note = p("note");
            if approve == Some(false) && note.chars().count() < 3 {
                missing.push(missing_label("note"));
            }
            let employee_name = request
                .as_ref()
                .and_then(|r| {
                    service
                        .store()
                        .employee(r.employee_id)
                        .ok()
                        .map(|e| e.full_name)
                })
                .unwrap_or_default();
            Ok(view(
                kind,
                if title.trim().is_empty() {
                    "Decide leave".into()
                } else {
                    title.into()
                },
                if summary.trim().is_empty() {
                    "Leave decision ready to confirm.".into()
                } else {
                    summary.into()
                },
                serde_json::json!({
                    "request_id": request_id,
                    "employee_name": employee_name,
                    "approve": approve.unwrap_or(false),
                    "note": note,
                }),
                missing,
            ))
        }
        "reject_candidate" => {
            let mut missing = Vec::new();
            let application_id = p("application_id");
            let application = application_id
                .parse::<hragents_core::ids::ApplicationId>()
                .ok()
                .and_then(|id| service.store().application(id).ok());
            if application.is_none() {
                missing.push(missing_label("application"));
            }
            let reason = p("reason");
            // Mirrors the gated-rejection floor: enforced again at confirm time.
            if reason.chars().count() < 10 {
                missing.push(missing_label("reason"));
            }
            let candidate_name = application
                .as_ref()
                .and_then(|a| {
                    service
                        .store()
                        .candidate(a.candidate_id)
                        .ok()
                        .map(|c| c.full_name)
                })
                .unwrap_or_default();
            Ok(view(
                kind,
                if title.trim().is_empty() {
                    "Reject candidate".into()
                } else {
                    title.into()
                },
                if summary.trim().is_empty() {
                    "Rejection is gated: confirm applies the merit-floor check and a fresh-password gate where required.".into()
                } else {
                    summary.into()
                },
                serde_json::json!({"application_id": application_id, "candidate_name": candidate_name, "reason": reason}),
                missing,
            ))
        }
        "create_employee" => {
            let mut missing = Vec::new();
            for key in [
                "employee_no",
                "full_name",
                "job_title",
                "org_unit",
                "hire_date",
            ] {
                if p(key).is_empty() {
                    missing.push(missing_label(key));
                }
            }
            if !p("hire_date").is_empty()
                && p("hire_date")
                    .parse::<hragents_core::time::BusinessDate>()
                    .is_err()
            {
                missing.push(missing_label("hire_date"));
            }
            Ok(view(
                kind,
                if title.trim().is_empty() {
                    "Create employee".into()
                } else {
                    title.into()
                },
                if summary.trim().is_empty() {
                    "Employee draft ready to confirm.".into()
                } else {
                    summary.into()
                },
                serde_json::json!({
                    "employee_no": p("employee_no"),
                    "full_name": p("full_name"),
                    "job_title": p("job_title"),
                    "org_unit": p("org_unit"),
                    "hire_date": p("hire_date"),
                    "email": p("email"),
                    "phone": p("phone"),
                }),
                missing,
            ))
        }
        other => Err(invalid(format!(
            "unsupported proposal kind {other:?}; use record_leave, record_checkin, advance_application, create_job, decide_leave, reject_candidate, or create_employee"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_parses_tool_proposal_final_and_garbage() {
        match parse_envelope("{\"tool\": \"rank\", \"args\": {\"job_id\": \"1\"}}") {
            AgentEnvelope::Tool { name, .. } => assert_eq!(name, "rank"),
            _ => panic!("expected tool"),
        }
        match parse_envelope("```json\n{\"final\": \"hello\"}\n```") {
            AgentEnvelope::Final(text) => assert_eq!(text, "hello"),
            _ => panic!("expected final"),
        }
        match parse_envelope(
            "{\"proposal\": {\"kind\": \"create_job\", \"title\": \"t\", \"summary\": \"s\", \"payload\": {}}}",
        ) {
            AgentEnvelope::Proposal { proposal } => assert_eq!(proposal.kind, "create_job"),
            _ => panic!("expected proposal"),
        }
        match parse_envelope("just some prose") {
            AgentEnvelope::Final(text) => assert_eq!(text, "just some prose"),
            _ => panic!("expected prose fallback"),
        }
    }

    #[test]
    fn unknown_tool_and_kind_are_clear_errors() {
        let service = AppService::open_in_memory().unwrap();
        assert!(execute_read_tool(&service, "teleport", &serde_json::Value::Null).is_err());
        assert!(validate_proposal(&service, "teleport", "t", "s", &serde_json::json!({})).is_err());
    }

    #[test]
    fn record_leave_validation_lists_missing_before_confirm() {
        let service = AppService::open_in_memory().unwrap();
        let view =
            validate_proposal(&service, "record_leave", "", "", &serde_json::json!({})).unwrap();
        assert_eq!(view.kind, "record_leave");
        assert!(view.missing.contains(&"employee".to_owned()));
        assert!(view.missing.contains(&"leave_type".to_owned()));
        assert!(view.missing.contains(&"dates".to_owned()));
        assert!(view.missing.contains(&"reason".to_owned()));
    }

    #[test]
    fn create_job_validation_accepts_a_complete_draft() {
        let service = AppService::open_in_memory().unwrap();
        let view = validate_proposal(
            &service,
            "create_job",
            "Backend Engineer",
            "Open a backend role.",
            &serde_json::json!({"title": "Backend Engineer", "org_unit": "Product"}),
        )
        .unwrap();
        assert!(view.missing.is_empty());
        assert_eq!(view.payload["title"], "Backend Engineer");
    }
}
