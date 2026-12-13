import { useState } from "react";
import { Check, X } from "lucide-react";
import type { AgentChatItem } from "./useAgent";
import { PasswordField } from "./ui";
import { useT } from "../i18n";
import type { StringKey } from "../i18n";

function fmtTime(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
}

function fmtMoneySen(sen: unknown): string {
  const n = Number(sen);
  if (!Number.isFinite(n) || n === 0) return "—";
  return `Rp ${new Intl.NumberFormat("id-ID", { maximumFractionDigits: 0 }).format(Math.round(n / 100))}`;
}

function fmtBp(bp: unknown): string {
  const n = Number(bp);
  return Number.isFinite(n) ? `${Math.round(n / 100)}%` : "—";
}

const MISSING_KEYS = [
  "employee",
  "leave_type",
  "dates",
  "reason",
  "days",
  "date",
  "time",
  "application",
  "stage",
  "title",
  "org_unit",
  "request",
  "decision",
  "note",
  "hire_date",
  "employee_no",
  "full_name",
  "job_title",
  "amount",
  "assignment",
  "balance",
  "body",
  "candidate",
  "channel",
  "checkin",
  "code",
  "consent",
  "cycle",
  "description",
  "document",
  "document_type",
  "evaluation",
  "goal",
  "job",
  "kind",
  "loan",
  "mask",
  "message",
  "name",
  "offer",
  "offer_state",
  "overlap",
  "override",
  "owner",
  "policy",
  "position",
  "progress",
  "reviewer",
  "run",
  "salary",
  "schedule",
  "severity",
  "slot",
  "slots",
  "slug",
  "status",
  "step",
  "subject",
] as const;

function missingLabel(code: string, t: (key: StringKey) => string): string {
  if ((MISSING_KEYS as readonly string[]).includes(code)) return t(`agent_m_${code}` as StringKey);
  return code.replace(/_/g, " ");
}

const LABELS: Record<string, StringKey> = {
  employee_name: "agent_f_employee",
  leave_type_name: "agent_f_type",
  candidate_name: "agent_f_candidate",
  position_title: "agent_f_position",
  document_type: "agent_f_document_type",
  filename: "agent_f_document",
  start_date: "agent_f_start",
  end_date: "agent_f_end",
  date: "agent_f_date",
  last_day: "agent_f_last_day",
  starts_on: "agent_f_start",
  ends_on: "agent_f_end",
  expires_on: "agent_f_expires",
  due_on: "agent_f_due",
  until: "agent_f_expires",
  stage: "agent_f_stage",
  to_stage: "agent_f_stage",
  status: "agent_f_status",
  to_status: "agent_f_status",
  kind: "agent_f_kind",
  channel: "agent_f_channel",
  subject: "agent_f_subject",
  body: "agent_f_body",
  severity: "agent_f_severity",
  slug: "agent_f_slug",
  code: "agent_f_code",
  policy: "agent_f_policy",
  reason: "agent_f_reason",
  note: "agent_f_note",
  title: "agent_f_title",
  name: "agent_f_name",
  step_title: "agent_f_step",
  step_key: "agent_f_step",
  reviewer_name: "agent_f_reviewer",
  cycle_name: "agent_f_cycle",
  subject_name: "agent_f_name",
  subject_type: "agent_f_type",
  progress_bp: "agent_f_progress",
  from_bp: "agent_f_from_progress",
  outstanding_sen: "agent_f_outstanding",
  principal_sen: "agent_f_principal",
  monthly_installment_sen: "agent_f_installment",
  workdays_mask: "agent_f_mask",
  grace_minutes: "agent_f_grace",
  start_minute: "agent_f_start",
  end_minute: "agent_f_end",
  blockers_count: "agent_f_blockers",
  current_days: "agent_f_current_days",
  days: "agent_f_days",
  year: "agent_f_year",
  template: "agent_f_template",
  withhold: "agent_f_withhold",
  approve: "agent_f_decision",
  phone: "agent_f_phone",
  email: "agent_f_email",
  paid: "agent_f_paid",
  description: "agent_f_body",
  org_unit: "agent_f_unit",
  job_title: "agent_f_title",
  hire_date: "agent_f_hire",
};

const HIDDEN_KEYS = new Set([
  "employee_id",
  "candidate_id",
  "application_id",
  "leave_type_id",
  "message_id",
  "offer_id",
  "job_id",
  "loan_id",
  "goal_id",
  "cycle_id",
  "document_id",
  "request_id",
  "schedule_id",
  "checkin_id",
  "assignment_id",
  "run_id",
  "subject_id",
  "from_stage",
  "starts_at_millis",
]);

function rowsFor(item: AgentChatItem, t: (key: StringKey) => string): [string, string][] {
  const p = (item.proposal?.payload ?? {}) as Record<string, unknown>;
  const s = (v: unknown) => (v === null || v === undefined ? "" : String(v));
  // Full text, never truncated: the operator authorises exactly what
  // the rows show. Long bodies render in a scrollable block (and need
  // an explicit review acknowledgement) in the card below.
  const body = s(p.body) || s(p.description);
  switch (item.proposal?.kind) {
    case "record_leave":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_type"), s(p.leave_type_name) || s(p.leave_type_id)],
        [t("agent_f_dates"), `${s(p.start_date)} → ${s(p.end_date)}`],
        [t("agent_f_days"), String(Number(p.days_x2) / 2)],
        [t("agent_f_reason"), s(p.reason)],
      ];
    case "record_checkin":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_date"), s(p.date)],
        [t("agent_f_time"), `${fmtTime(Number(p.in_minute))}–${fmtTime(Number(p.out_minute))}`],
        [t("agent_f_note"), s(p.note)],
      ];
    case "update_checkin":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_date"), s(p.date)],
        [t("agent_f_time"), `${fmtTime(Number(p.from_in_minute))}–${fmtTime(Number(p.from_out_minute))} → ${fmtTime(Number(p.in_minute))}–${fmtTime(Number(p.out_minute))}`],
        [t("agent_f_note"), s(p.note)],
      ];
    case "advance_application":
      return [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.application_id)],
        [t("agent_f_stage"), `${s(p.from_stage)} → ${s(p.to_stage)}`],
      ];
    case "create_job":
      return [
        [t("agent_f_title"), s(p.title)],
        [t("agent_f_unit"), s(p.org_unit)],
      ];
    case "set_job_status":
      return [
        [t("agent_f_title"), s(p.title) || s(p.job_id)],
        [t("agent_f_status"), `${s(p.from_status)} → ${s(p.to_status)}`],
      ];
    case "decide_leave":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.request_id)],
        [t("agent_f_dates"), `${s(p.start_date)} → ${s(p.end_date)}`],
        [t("agent_f_days"), String(Number(p.days_x2) / 2)],
        [t("agent_f_decision"), p.approve ? t("agent_yes") : t("agent_no")],
        [t("agent_f_note"), s(p.note)],
      ];
    case "reject_candidate":
      return [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.application_id)],
        [t("agent_f_score"), p.overall_bp === null || p.overall_bp === undefined ? "—" : `${fmtBp(p.overall_bp)} (floor ${fmtBp(p.merit_floor_bp)})`],
        [t("agent_f_reason"), s(p.reason)],
      ];
    case "create_employee": {
      const rows: [string, string][] = [
        [t("agent_f_name"), s(p.full_name)],
        [t("agent_f_no"), s(p.employee_no)],
        [t("agent_f_title"), s(p.job_title)],
        [t("agent_f_unit"), s(p.org_unit)],
        [t("agent_f_hire"), s(p.hire_date)],
        [t("agent_f_ptkp"), s(p.ptkp_status) || "—"],
        [t("agent_f_dependents"), s(p.dependents)],
      ];
      if (s(p.jkk_risk_class)) rows.push([t("agent_f_jkk"), s(p.jkk_risk_class)]);
      if (s(p.email)) rows.push([t("agent_f_email"), s(p.email)]);
      if (s(p.phone)) rows.push([t("agent_f_phone"), s(p.phone)]);
      return rows;
    }
    case "save_job_rubric": {
      const rubric = (p.rubric ?? {}) as Record<string, unknown>;
      const dims = Array.isArray(rubric.dimensions)
        ? (rubric.dimensions as Record<string, unknown>[])
        : [];
      const dimText = dims
        .map((d) => `${s(d.label) || s(d.key)} (${s(d.weight_bp)})`)
        .join(" · ");
      const pct = (v: unknown) => (s(v) ? `${(Number(v) / 100).toFixed(1)}%` : "—");
      return [
        [t("agent_f_title"), s(p.title) || s(p.job_id)],
        [t("agent_f_name"), s(rubric.name)],
        [t("agent_f_dimensions"), dimText || "—"],
        [t("agent_f_merit_floor"), pct(rubric.merit_floor_bp)],
        [t("agent_f_sigma"), pct(rubric.sigma_limit_bp)],
      ];
    }
    case "draft_message":
      return [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.candidate_id)],
        [t("agent_f_kind"), s(p.kind)],
        [t("agent_f_channel"), s(p.channel)],
        [t("agent_f_subject"), s(p.subject)],
        [t("agent_f_body"), body],
      ];
    case "save_message_template":
      return [
        [t("agent_f_name"), s(p.name)],
        [t("agent_f_kind"), s(p.kind)],
        [t("agent_f_channel"), s(p.channel)],
        [t("agent_f_subject"), s(p.subject)],
        [t("agent_f_body"), body],
      ];
    case "delete_message_template":
      return [[t("agent_f_name"), s(p.template_name) || s(p.template_id)]];
    case "queue_message":
      return [
        [t("agent_f_candidate"), s(p.candidate_name)],
        [t("agent_f_channel"), s(p.channel)],
        [t("agent_f_subject"), s(p.subject)],
        [t("agent_f_body"), body],
      ];
    case "cancel_message":
      return [
        [t("agent_f_candidate"), s(p.candidate_name)],
        [t("agent_f_reason"), s(p.reason)],
      ];
    case "record_inbound_reply":
      return [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.candidate_id)],
        [t("agent_f_body"), body],
      ];
    case "create_offer": {
      const rows: [string, string][] = [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.application_id)],
        [t("agent_f_position"), s(p.position_title)],
        [t("agent_f_salary"), fmtMoneySen(p.salary_sen)],
        [t("agent_f_start"), s(p.start_date)],
        [t("agent_f_expires"), s(p.expires_on)],
      ];
      if (s(p.note)) rows.push([t("agent_f_note"), s(p.note)]);
      return rows;
    }
    case "approve_offer":
    case "send_offer":
    case "generate_offer_letter":
    case "onboard_accepted_offer":
      return [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.offer_id)],
        [t("agent_f_position"), s(p.position_title)],
        [t("agent_f_salary"), fmtMoneySen(p.salary_sen)],
        [t("agent_f_status"), s(p.status)],
      ];
    case "generate_feedback":
      return [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.application_id)],
        [t("agent_f_title"), s(p.job_title)],
      ];
    case "propose_schedule": {
      const slots = Array.isArray(p.slots) ? (p.slots as Record<string, unknown>[]) : [];
      const summary = slots
        .map((slot) => `${s(slot.date)} ${fmtTime(Number(slot.start_minute))} (${s(slot.duration_minutes)}m, ${s(slot.mode)})`)
        .join(" · ");
      return [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.application_id)],
        [t("agent_f_slots"), summary],
      ];
    }
    case "confirm_schedule":
      return [
        [t("agent_f_slot"), p.starts_at_millis ? new Date(Number(p.starts_at_millis)).toLocaleString() : "—"],
        [t("agent_f_duration"), `${s(p.duration_minutes)} ${t("agent_f_minutes")}`],
        [t("agent_f_channel"), s(p.mode)],
        [t("agent_f_document"), s(p.location)],
      ];
    case "start_onboarding":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_template"), s(p.template)],
      ];
    case "complete_onboarding_step":
    case "complete_offboarding_step":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_step"), s(p.step_title) || s(p.step_key)],
      ];
    case "skip_onboarding_step":
    case "skip_offboarding_step":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_step"), s(p.step_title) || s(p.step_key)],
        [t("agent_f_reason"), s(p.reason)],
      ];
    case "create_contract":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_kind"), s(p.kind)],
        [t("agent_f_dates"), `${s(p.start_date)} → ${s(p.end_date)}`],
      ];
    case "create_shift":
      return [
        [t("agent_f_name"), s(p.name)],
        [t("agent_f_time"), `${fmtTime(Number(p.start_minute))}–${fmtTime(Number(p.end_minute))}`],
        [t("agent_f_grace"), `${s(p.grace_minutes)} ${t("agent_f_minutes")}`],
        [t("agent_f_mask"), s(p.workdays_mask)],
      ];
    case "create_leave_type":
      return [
        [t("agent_f_name"), s(p.name)],
        [t("agent_f_days"), s(p.days)],
        [t("agent_f_paid"), p.paid ? t("agent_yes") : t("agent_no")],
      ];
    case "set_leave_entitlement":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_type"), s(p.leave_type_name) || s(p.leave_type_id)],
        [t("agent_f_year"), s(p.year)],
        [t("agent_f_current_days"), `${s(p.current_days)} → ${s(p.days)}`],
      ];
    case "create_document_request":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_document_type"), s(p.document_type)],
        [t("agent_f_due"), s(p.due_on)],
      ];
    case "verify_document":
      return [[t("agent_f_document"), s(p.filename) || s(p.document_id)]];
    case "attach_document_request":
      return [
        [t("agent_f_employee"), s(p.employee_name)],
        [t("agent_f_document_type"), s(p.document_type)],
        [t("agent_f_document"), s(p.filename) || s(p.document_id)],
      ];
    case "verify_document_request":
      return [
        [t("agent_f_employee"), s(p.employee_name)],
        [t("agent_f_document_type"), s(p.document_type)],
      ];
    case "reject_document_request":
      return [
        [t("agent_f_document_type"), s(p.document_type)],
        [t("agent_f_reason"), s(p.reason)],
      ];
    case "create_review_cycle":
      return [
        [t("agent_f_name"), s(p.name)],
        [t("agent_f_dates"), `${s(p.starts_on)} → ${s(p.ends_on)}`],
      ];
    case "create_review_assignment":
      return [
        [t("agent_f_cycle"), s(p.cycle_name) || s(p.cycle_id)],
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_reviewer"), s(p.reviewer_name)],
      ];
    case "summarize_review":
      return [
        [t("agent_f_employee"), s(p.employee_name)],
        [t("agent_f_reviewer"), s(p.reviewer_name)],
      ];
    case "create_goal":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_title"), s(p.title)],
      ];
    case "update_goal_progress":
      return [
        [t("agent_f_title"), s(p.title) || s(p.goal_id)],
        [t("agent_f_employee"), s(p.employee_name)],
        [t("agent_f_progress"), `${fmtBp(p.from_bp)} → ${fmtBp(p.progress_bp)}`],
      ];
    case "start_offboarding":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_last_day"), s(p.last_day)],
      ];
    case "record_offboarding_final_pay":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_period"), s(p.period) || s(p.run_id)],
      ];
    case "finish_offboarding":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_last_day"), s(p.last_day)],
      ];
    case "create_erasure_request":
      return [
        [t("agent_f_name"), s(p.subject_name) || s(p.subject_id)],
        [t("agent_f_type"), s(p.subject_type)],
        [t("agent_f_reason"), s(p.reason)],
        [t("agent_f_blockers"), s(p.blockers_count)],
      ];
    case "create_retention_hold":
      return [
        [t("agent_f_name"), s(p.subject_name) || s(p.subject_id)],
        [t("agent_f_type"), s(p.subject_type)],
        [t("agent_f_reason"), s(p.reason)],
        [t("agent_f_expires"), s(p.until)],
      ];
    case "report_breach":
      return [
        [t("agent_f_title"), s(p.title)],
        [t("agent_f_severity"), s(p.severity)],
        [t("agent_f_body"), body],
      ];
    case "withdraw_consent":
      return [
        [t("agent_f_name"), s(p.subject_name) || s(p.subject_id)],
        [t("agent_f_type"), s(p.subject_type)],
        [t("agent_f_reason"), s(p.reason)],
      ];
    case "add_public_holiday":
      return [
        [t("agent_f_date"), s(p.date)],
        [t("agent_f_name"), s(p.name)],
      ];
    case "save_policy_document":
      return [
        [t("agent_f_title"), s(p.title)],
        [t("agent_f_slug"), s(p.slug)],
        [t("agent_f_body"), body],
      ];
    case "create_loan":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.employee_id)],
        [t("agent_f_principal"), fmtMoneySen(p.principal_sen)],
        [t("agent_f_installment"), fmtMoneySen(p.monthly_installment_sen)],
        [t("agent_f_start"), s(p.start_date)],
      ];
    case "close_loan":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.loan_id)],
        [t("agent_f_outstanding"), fmtMoneySen(p.outstanding_sen)],
        [t("agent_f_reason"), s(p.reason)],
      ];
    case "resolve_payroll_anomaly":
      return [
        [t("agent_f_code"), s(p.code)],
        [t("agent_f_employee"), s(p.employee_name)],
        [t("agent_f_note"), s(p.note)],
      ];
    case "set_thr_policy":
      return [[t("agent_f_policy"), s(p.policy)]];
    case "set_thr_pph21_policy":
      return [[t("agent_f_withhold"), p.withhold ? t("agent_yes") : t("agent_no")]];
    default:
      return Object.entries(p)
        .filter(([key, value]) => !HIDDEN_KEYS.has(key) && value !== null && value !== undefined && value !== "" && !Array.isArray(value))
        .map(([key, value]) => {
          const labelKey = LABELS[key];
          let display: string;
          if (key.endsWith("_sen")) display = fmtMoneySen(value);
          else if (typeof value === "boolean") display = value ? t("agent_yes") : t("agent_no");
          else if (key === "body" || key === "description") display = s(value);
          else if (value !== null && typeof value === "object") display = JSON.stringify(value);
          else display = s(value);
          return [labelKey ? t(labelKey) : key, display] as [string, string];
        });
  }
}

/** A proposed HR action. Nothing runs until the operator confirms; the
 *  backend re-validates the payload and executes through its gated service
 *  methods. Reauth kinds collect a fresh password locally in the card. */
export function ProposalCard({
  item,
  confirming,
  onConfirm,
  onCancel,
}: {
  item: AgentChatItem;
  confirming: boolean;
  onConfirm: (item: AgentChatItem, password?: string) => void;
  onCancel: (item: AgentChatItem) => void;
}) {
  const t = useT() as (key: StringKey) => string;
  const [password, setPassword] = useState("");
  const [reviewedLong, setReviewedLong] = useState(false);
  const proposal = item.proposal;
  if (!proposal) return null;
  if (item.cancelled) {
    return <div className="small faint">{t("agent_cancelled")}</div>;
  }
  if (item.done) {
    return (
      <div className="bubble assistant">
        <Check size={13} style={{ display: "inline", verticalAlign: -2 }} /> {item.done}
      </div>
    );
  }
  const missing = proposal.missing ?? [];
  const needsPassword = Boolean(proposal.requires_reauth);
  const rows = rowsFor(item, t);
  const longBody = rows.some(([, value]) => value.length > 1200);
  const canConfirm =
    missing.length === 0 &&
    (!needsPassword || password.trim() !== "") &&
    (!longBody || reviewedLong);
  return (
    <div className="card" style={{ margin: "8px 0 0" }}>
      <div className="card-pad grid" style={{ gap: 8 }}>
        <div style={{ fontWeight: 650 }}>{proposal.title}</div>
        <div className="small">{proposal.summary}</div>
        <dl className="small" style={{ margin: 0, display: "grid", gap: 4 }}>
          {rows.map(([label, value]) => (
            <div key={label} className="row" style={{ gap: 8 }}>
              <dt className="faint" style={{ minWidth: 92 }}>{label}</dt>
              <dd style={{ margin: 0, fontWeight: 550, minWidth: 0, flex: 1 }}>
                {value.length > 240 ? (
                  <pre className="proposal-body">{value}</pre>
                ) : (
                  value || "—"
                )}
              </dd>
            </div>
          ))}
        </dl>
        {longBody ? (
          <label className="row small" style={{ gap: 8, alignItems: "flex-start" }}>
            <input type="checkbox" checked={reviewedLong} onChange={(event) => setReviewedLong(event.target.checked)} />
            <span>{t("agent_review_long_body")}</span>
          </label>
        ) : null}
        {missing.length > 0 ? (
          <div className="small">
            <span className="faint">{t("agent_still_needed")}: </span>
            {missing.map((code) => missingLabel(code, t)).join(", ")}
            <div className="faint" style={{ marginTop: 4 }}>{t("agent_hint_missing")}</div>
          </div>
        ) : null}
        {needsPassword ? (
          <label className="small grid" style={{ gap: 4 }}>
            <span className="faint">{t("agent_password")}</span>
            <PasswordField
              value={password}
              onChange={setPassword}
              autoComplete="current-password"
              ariaLabel={t("agent_password")}
            />
            <span className="faint">{t("agent_password_hint")}</span>
          </label>
        ) : null}
        <div className="row" style={{ gap: 8 }}>
          {missing.length === 0 ? (
            <button
              className="btn primary sm"
              type="button"
              disabled={confirming || !canConfirm}
              onClick={() => {
                // Keep the password until the outcome is known: clearing
                // it here forced a retype whenever execution failed
                // (e.g. a typo'd password). The card unmounts on success.
                onConfirm(item, password.trim() ? password : undefined);
              }}
            >
              {confirming ? t("agent_working") : t("agent_confirm")}
            </button>
          ) : null}
          <button className="btn ghost sm" type="button" disabled={confirming} onClick={() => onCancel(item)}>
            <X size={13} /> {t("agent_cancel")}
          </button>
        </div>
      </div>
    </div>
  );
}
