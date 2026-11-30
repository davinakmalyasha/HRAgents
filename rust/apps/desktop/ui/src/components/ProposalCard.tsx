import { Check, X } from "lucide-react";
import type { AgentChatItem } from "./useAgent";
import { useT } from "../i18n";

function fmtTime(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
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
] as const;

function missingLabel(code: string, t: (key: string) => string): string {
  const key = `agent_m_${code}`;
  if ((MISSING_KEYS as readonly string[]).includes(code)) return t(key);
  return code.replace(/_/g, " ");
}

function rowsFor(item: AgentChatItem, t: (key: string) => string): [string, string][] {
  const p = (item.proposal?.payload ?? {}) as Record<string, unknown>;
  const s = (v: unknown) => (v === null || v === undefined ? "" : String(v));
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
    case "decide_leave":
      return [
        [t("agent_f_employee"), s(p.employee_name) || s(p.request_id)],
        [t("agent_f_dates"), s(p.request_id)],
        [t("agent_f_decision"), p.approve ? t("agent_yes") : t("agent_no")],
        [t("agent_f_note"), s(p.note)],
      ];
    case "reject_candidate":
      return [
        [t("agent_f_candidate"), s(p.candidate_name) || s(p.application_id)],
        [t("agent_f_reason"), s(p.reason)],
      ];
    case "create_employee":
      return [
        [t("agent_f_name"), s(p.full_name)],
        [t("agent_f_no"), s(p.employee_no)],
        [t("agent_f_title"), s(p.job_title)],
        [t("agent_f_unit"), s(p.org_unit)],
        [t("agent_f_hire"), s(p.hire_date)],
      ];
    default:
      return Object.entries(p).map(([k, v]) => [k, s(v)]);
  }
}

/** A proposed HR action. Nothing runs until the operator confirms; the
 *  existing gated command executes and its own gates still apply. */
export function ProposalCard({
  item,
  confirming,
  onConfirm,
  onCancel,
}: {
  item: AgentChatItem;
  confirming: boolean;
  onConfirm: (item: AgentChatItem) => void;
  onCancel: (item: AgentChatItem) => void;
}) {
  const t = useT() as (key: string) => string;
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
  return (
    <div className="card" style={{ margin: "8px 0 0" }}>
      <div className="card-pad grid" style={{ gap: 8 }}>
        <div style={{ fontWeight: 650 }}>{proposal.title}</div>
        <div className="small">{proposal.summary}</div>
        <dl className="small" style={{ margin: 0, display: "grid", gap: 4 }}>
          {rowsFor(item, t).map(([label, value]) => (
            <div key={label} className="row" style={{ gap: 8 }}>
              <dt className="faint" style={{ minWidth: 92 }}>{label}</dt>
              <dd style={{ margin: 0, fontWeight: 550 }}>{value || "—"}</dd>
            </div>
          ))}
        </dl>
        {missing.length > 0 ? (
          <div className="small">
            <span className="faint">{t("agent_still_needed")}: </span>
            {missing.map((code) => missingLabel(code, t)).join(", ")}
            <div className="faint" style={{ marginTop: 4 }}>{t("agent_hint_missing")}</div>
          </div>
        ) : null}
        <div className="row" style={{ gap: 8 }}>
          {missing.length === 0 ? (
            <button className="btn primary sm" type="button" disabled={confirming} onClick={() => onConfirm(item)}>
              {confirming ? t("agent_working") : t("agent_confirm")}
            </button>
          ) : null}
          <button className="btn ghost sm" type="button" onClick={() => onCancel(item)}>
            <X size={13} /> {t("agent_cancel")}
          </button>
        </div>
      </div>
    </div>
  );
}
