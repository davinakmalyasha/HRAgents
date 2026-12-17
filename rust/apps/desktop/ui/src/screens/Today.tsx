import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  ArrowRight,
  CalendarDays,
  CheckCircle2,
  FileText,
  ShieldCheck,
  Users,
  Wallet,
} from "lucide-react";
import { businessToday, command, formatDate, formatDateTime, formatDays } from "../api";
import { fetchAllPages } from "../paged";
import type { ApprovalRequest, CandidateMessage, DailyBriefing, Employee, LeaveBalance, Page, Reminder, SessionView, TodayView } from "../types";
import type { Surface } from "../nav";
import { Avatar, EmptyState, ErrorBox, StatusPill, errorMessage } from "../components/ui";
import { useT } from "../i18n";
import { briefingText, reminderDetail, reminderTitle } from "../localized-text";

function approvalIcon(kind: string) {
  if (kind === "payroll_sign_off") return Wallet;
  if (kind === "document") return FileText;
  if (kind === "leave") return CalendarDays;
  return ShieldCheck;
}

/** Where a queue item opens, with its subject id preserved end-to-end. */
function subjectRoute(subjectType: string, subjectId: string | null | undefined): { surface: Surface; id?: string } | null {
  if (!subjectId) return null;
  switch (subjectType) {
    case "payroll_run":
      return { surface: "pay", id: subjectId };
    case "application":
    case "candidate":
    case "job":
    case "message":
    case "schedule_proposal":
    case "offer":
      return { surface: "hire", id: subjectId };
    case "erasure_request":
      return { surface: "settings", id: subjectId };
    default:
      return { surface: "people", id: subjectId };
  }
}

function approvalRoute(approval: ApprovalRequest): { surface: Surface; id?: string } {
  switch (approval.kind) {
    case "payroll_sign_off":
      return { surface: "pay", id: approval.subject_id };
    case "rejection_override":
    case "offer_approval":
      return { surface: "hire", id: approval.subject_id };
    case "erasure":
      return { surface: "settings", id: approval.subject_id };
    default:
      return subjectRoute(approval.subject_type, approval.subject_id) ?? { surface: "people" };
  }
}

export function Today({
  session,
  onNavigate,
}: {
  session: SessionView;
  onNavigate: (surface: Surface, id?: string) => void;
}) {
  const t = useT();
  const today = useQuery({ queryKey: ["today"], queryFn: () => command<TodayView>("today") });
  const reminders = useQuery({ queryKey: ["reminders"], queryFn: () => command<Reminder[]>("reminders") });
  const outbox = useQuery({ queryKey: ["outbox"], queryFn: () => command<CandidateMessage[]>("outbox_pending") });
  const briefing = useQuery({ queryKey: ["briefing"], queryFn: () => command<DailyBriefing>("daily_briefing") });
  const [showAllApprovals, setShowAllApprovals] = useState(false);
  const data = today.data;
  const approvals = data?.approvals ?? [];
  const payrollApproval = approvals.find((approval) => approval.kind === "payroll_sign_off");
  const reminderList = reminders.data ?? [];
  const outboxList = outbox.data ?? [];
  const briefingLines = briefing.data?.items.length
    ? briefing.data.items.map((item) => briefingText(item, t))
    : briefing.data?.sentences ?? [];

  if (today.isPending) {
    return (
      <div aria-busy="true" aria-label={t("today_loading_aria")}>
        <div className="page-head">
          <div>
            <h1>{t("nav_today")}</h1>
            <p className="faint">{t("today_loading_queue")}</p>
          </div>
        </div>
        <div className="grid kpis">
          {[0, 1, 2, 3].map((key) => (
            <div className="card skeleton" key={key} style={{ height: 96 }} />
          ))}
        </div>
        <div className="grid two-col">
          <div className="card skeleton" style={{ height: 260 }} />
          <div className="card skeleton" style={{ height: 260 }} />
        </div>
      </div>
    );
  }

  if (today.isError) {
    return (
      <div className="grid" style={{ gap: 12 }}>
        <ErrorBox>{t("today_load_error", { error: errorMessage(today.error) })}</ErrorBox>
        <button className="btn sm" style={{ width: "fit-content" }} onClick={() => void today.refetch()}>
          {t("retry")}
        </button>
      </div>
    );
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_today")}</h1>
          <p>
            {session.display_name},{" "}
            {approvals.length === 0
              ? t("today_nothing_waiting")
              : approvals.length === 1
                ? t("today_decisions_one")
                : t("today_decisions_other", { count: approvals.length })}{" "}
            <span className="faint">{formatDate(businessToday())}</span>
          </p>
        </div>
        <div className="page-actions">
          <button className="btn" onClick={() => onNavigate("hire")}>
            {t("today_import_cv")}
          </button>
          <button className="btn primary" onClick={() => onNavigate("people")}>
            {t("today_add_employee")}
            <ArrowRight size={15} />
          </button>
        </div>
      </div>

      <div className="grid kpis">
        <div className="card kpi">
          <div className="label">
            <Users size={13} /> {t("today_headcount")}
          </div>
          <div className="value">{data?.headcount ?? "—"}</div>
          <div className="hint">{t("today_headcount_hint")}</div>
        </div>
        <div className="card kpi">
          <div className="label">
            <ShieldCheck size={13} /> {t("today_decisions")}
          </div>
          <div className="value">{approvals.length}</div>
          <div className="hint">{t("today_urgent", { count: approvals.filter((a) => a.priority === "urgent").length })}</div>
        </div>
        <div className="card kpi">
          <div className="label">
            <CheckCircle2 size={13} /> {t("today_onboarding")}
          </div>
          <div className="value">{data?.open_onboarding.length ?? "—"}</div>
          <div className="hint">{t("today_in_progress")}</div>
        </div>
        <div className="card kpi">
          <div className="label">
            <Wallet size={13} /> {t("today_payroll")}
          </div>
          <div className="value" style={{ fontSize: 20 }}>
            {payrollApproval ? t("today_needs_signoff") : t("today_clear")}
          </div>
          <div className="hint">{t("today_no_payment")}</div>
        </div>
      </div>

      <div className="grid two-col">
        <div className="grid" style={{ alignContent: "start" }}>
          <section className="card">
            <div className="card-head">
              <h2>{t("today_decisions")}</h2>
              <span className="sub">{t("today_one_action")}</span>
              <button className="btn ghost sm" style={{ marginLeft: "auto" }} onClick={() => onNavigate("pay")}>
                {t("today_open_payroll")}
              </button>
            </div>
            {approvals.length === 0 ? (
              <EmptyState title={t("today_nothing_waiting_title")} body={t("today_nothing_waiting_body")} />
            ) : (
              <>
              {approvals.slice(0, showAllApprovals ? approvals.length : 10).map((approval) => {
                const Icon = approvalIcon(approval.kind);
                return (
                  <div className="list-row" key={approval.id}>
                    <span className={`icon-box ${approval.priority === "urgent" ? "urgent" : approval.priority === "high" ? "warn" : ""}`}>
                      <Icon size={15} />
                    </span>
                    <div className="grow">
                      <div className="title">{approval.title}</div>
                      <div className="meta">{approval.summary}</div>
                    </div>
                    <StatusPill
                      tone={approval.priority === "urgent" ? "bad" : approval.priority === "high" ? "warn" : "neutral"}
                      label={approval.priority}
                    />
                    <button
                      type="button"
                      className="btn sm"
                      aria-label={`${t("today_review")}: ${approval.title}`}
                      onClick={() => {
                        const route = approvalRoute(approval);
                        onNavigate(route.surface, route.id);
                      }}
                    >
                      {t("today_review")}
                    </button>
                  </div>
                );
              })}
              {approvals.length > 10 ? (
                <div className="card-pad small faint row" style={{ gap: 8, alignItems: "center" }}>
                  {showAllApprovals ? null : <span>{t("today_more_decisions", { count: approvals.length - 10 })}</span>}
                  <button className="btn sm" type="button" aria-expanded={showAllApprovals} onClick={() => setShowAllApprovals((v) => !v)}>
                    {showAllApprovals
                      ? t("today_show_fewer_decisions")
                      : t("today_show_all_decisions", { count: approvals.length })}
                  </button>
                </div>
              ) : null}
              </>
            )}
          </section>

          <section className="card">
            <div className="card-head">
              <h2>{t("today_onboarding_progress")}</h2>
              <span className="sub">{t("today_chase_next")}</span>
            </div>
            {data && data.open_onboarding.length > 0 ? (
              data.open_onboarding.map((item) => (
                <div className="list-row" key={item}>
                  <Avatar name={item} />
                  <div className="grow">
                    <div className="title">{item.split(" — ")[0]}</div>
                    <div className="meta">{item.split(" — ")[1]}</div>
                  </div>
                  <button className="btn sm" onClick={() => onNavigate("people")}>
                    {t("today_open_checklist")}
                  </button>
                </div>
              ))
            ) : (
              <>
                <EmptyState title={t("today_no_onboarding")} body={t("today_start_plan")} />
                <div className="row" style={{ justifyContent: "center", paddingBottom: 14 }}>
                  <button className="btn sm" type="button" onClick={() => onNavigate("people")}>
                    {t("today_open_checklist")}
                  </button>
                </div>
              </>
            )}
          </section>
        </div>

        <aside className="grid" style={{ alignContent: "start" }}>
          {briefing.isError ? (
            <section className="card card-pad" role="alert">
              <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("today_morning_briefing")}</div>
              <ErrorBox>{errorMessage(briefing.error)}</ErrorBox>
              <button className="btn sm" type="button" style={{ marginTop: 8 }} onClick={() => void briefing.refetch()}>
                {t("retry")}
              </button>
            </section>
          ) : briefing.isLoading ? (
            <section className="card card-pad" aria-busy="true" aria-label={t("common_loading")}>
              <div className="skeleton" style={{ height: 120 }} />
            </section>
          ) : briefing.data ? (
            <section className="card card-pad">
              <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("today_morning_briefing")}</div>
              {briefingLines.length > 0 ? (
                <ul className="small muted" style={{ margin: 0, paddingLeft: 18, lineHeight: 1.7 }}>
                  {briefingLines.map((sentence, index) => (
                    <li key={index}>{sentence}</li>
                  ))}
                </ul>
              ) : (
                <div className="small muted">{t("empty")}</div>
              )}
            </section>
          ) : null}
          {(reminderList.length > 0 || outboxList.length > 0 || reminders.isLoading || outbox.isLoading || reminders.isError || outbox.isError) && (
            <section className="card">
              <div className="card-head">
                <h2>{t("today_needs_attention")}</h2>
                <span className="pill">{reminderList.length + outboxList.length}</span>
              </div>
              {reminders.isLoading || outbox.isLoading ? (
                <div className="card-pad" aria-busy="true">
                  <div className="skeleton" style={{ height: 54 }} />
                </div>
              ) : null}
              {reminders.isError ? (
                <div className="card-pad">
                  <ErrorBox>{errorMessage(reminders.error)}</ErrorBox>
                  <button className="btn sm" type="button" style={{ marginTop: 8 }} onClick={() => void reminders.refetch()}>
                    {t("retry")}
                  </button>
                </div>
              ) : null}
              {outbox.isError ? (
                <div className="card-pad">
                  <ErrorBox>{errorMessage(outbox.error)}</ErrorBox>
                  <button className="btn sm" type="button" style={{ marginTop: 8 }} onClick={() => void outbox.refetch()}>
                    {t("retry")}
                  </button>
                </div>
              ) : null}
              {reminderList.map((item) => (
                <div className="list-row" key={`${item.kind}-${item.subject_id}`}>
                  <span className={`icon-box ${item.severity === "urgent" ? "urgent" : item.severity === "warning" ? "warn" : ""}`}>
                    <span style={{ fontWeight: 700, fontSize: 12 }}>!</span>
                  </span>
                  <div className="grow">
                    <div className="title wrap" title={reminderTitle(item, t)}>{reminderTitle(item, t)}</div>
                    <div className="meta wrap" title={reminderDetail(item, t)}>{reminderDetail(item, t)}</div>
                  </div>
                  <StatusPill
                    tone={item.severity === "urgent" ? "bad" : item.severity === "warning" ? "warn" : "neutral"}
                    label={item.severity}
                  />
                  {subjectRoute(item.subject_type, item.subject_id) ? (
                    <button
                      type="button"
                      className="btn sm"
                      aria-label={`${t("today_review")}: ${reminderTitle(item, t)}`}
                      onClick={() => {
                        const route = subjectRoute(item.subject_type, item.subject_id);
                        if (route) onNavigate(route.surface, route.id);
                      }}
                    >
                      {t("today_review")}
                    </button>
                  ) : null}
                </div>
              ))}
              {outboxList.map((item) => (
                <div className="list-row" key={item.id}>
                  <span className="icon-box warn">
                    <span style={{ fontWeight: 700, fontSize: 12 }}>✉</span>
                  </span>
                  <div className="grow">
                    <div className="title">{t("today_waiting_to_send", { kind: item.kind })}</div>
                    <div className="meta">{item.subject ?? item.body.slice(0, 80)} · {item.channel}</div>
                  </div>
                  <button className="btn sm" onClick={() => onNavigate("hire", item.application_id ?? undefined)}>
                    {t("today_open_case")}
                  </button>
                </div>
              ))}
            </section>
          )}
          <section className="card">
            <div className="card-head">
              <h2>{t("today_audit_receipts")}</h2>
              <span className="pill">{t("today_recent_count", { count: data?.recent_audit.length ?? 0 })}</span>
            </div>
            <div className="card-pad">
              {(data?.recent_audit ?? []).length === 0 ? <div className="small muted">{t("empty")}</div> : null}
              <div className="timeline">
                {(data?.recent_audit ?? []).map((entry) => (
                  <div className="tl-row" key={entry.entry_id}>
                    <span className="tl-dot" />
                    <div style={{ minWidth: 0 }}>
                      <div style={{ fontWeight: 550 }}>{entry.action.replaceAll(".", " · ")}</div>
                      <div className="small muted">
                        {entry.actor.display_name ?? entry.actor.actor_id} · {formatDateTime(entry.created_at)}
                      </div>
                      <div className="mono faint" style={{ marginTop: 2 }}>
                        {entry.entry_hash.slice(0, 16)}…
                      </div>
                    </div>
                  </div>
                ))}
              </div>
              <button className="btn sm" style={{ width: "100%", marginTop: 12 }} onClick={() => onNavigate("settings")}>
                {t("today_verify_chain")}
              </button>
            </div>
          </section>

          <LeaveSnapshot onNavigate={onNavigate} />
          {(data?.expiring_documents ?? []).length > 0 ? (
            <section className="card card-pad">
              <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("today_expiring_documents", { count: (data?.expiring_documents ?? []).length })}</div>
              <ul className="small muted" style={{ margin: 0, paddingLeft: 18, lineHeight: 1.7 }}>
                {(data?.expiring_documents ?? []).slice(0, 5).map((doc) => (
                  <li key={doc.id}>{doc.filename}{doc.expires_on ? ` — ${t("today_expires_on", { date: formatDate(doc.expires_on) })}` : ""}</li>
                ))}
              </ul>
              <button className="btn sm" style={{ marginTop: 10 }} onClick={() => onNavigate("people")}>{t("today_open_vault")}</button>
            </section>
          ) : null}
        </aside>
      </div>
    </>
  );
}

function LeaveSnapshot({ onNavigate }: { onNavigate: (surface: Surface, id?: string) => void }) {
  const t = useT();
  const year = Number(businessToday().slice(0, 4));
  const employees = useQuery({ queryKey: ["employees"], queryFn: () => fetchAllPages<Employee>((limit, offset) => command<Page<Employee>>("list_employees_page", { limit, offset })) });
  const balances = useQuery({ queryKey: ["leave-balances", year], queryFn: () => command<LeaveBalance[]>("leave_balances", { year }) });
  const [pickedId, setPickedId] = useState<string>("");
  const anyEmployee = pickedId && (employees.data ?? []).some((item) => item.id === pickedId) ? pickedId : ((employees.data ?? [])[0]?.id ?? "");
  const first = (employees.data ?? []).find((item) => item.id === anyEmployee) ?? null;
  // No selected employee yet (still loading, or an empty directory):
  // never aggregate every employee's balances into one person's snapshot.
  const mine = first ? (balances.data ?? []).filter((b) => b.employee_id === first.id) : [];
  const total = mine.reduce((s, b) => s + b.entitled_x2 + b.adjustment_x2, 0);
  const used = mine.reduce((s, b) => s + b.used_x2 + b.pending_x2, 0);
  const remaining = Math.max(total - used, 0);
  const pct = total > 0 ? Math.round((remaining / total) * 100) : 0;
  const loadFailed = employees.isError || balances.isError;
  const loadError = employees.isError ? employees.error : balances.isError ? balances.error : null;
  return (
    <section className="card card-pad" aria-busy={employees.isLoading || balances.isLoading}>
      <div className="row" style={{ justifyContent: "space-between", alignItems: "flex-start" }}>
        <div>
          <div style={{ fontWeight: 600 }}>{t("today_leave_snapshot")}</div>
          <div className="small muted">
            {employees.isLoading || balances.isLoading
              ? t("common_loading")
              : first
                ? `${first.full_name} · ${year}`
                : t("today_no_employees_year", { year })}
          </div>
        </div>
        <span className="pill">{loadFailed ? "—" : formatDays(remaining)}</span>
      </div>
      {loadFailed ? (
        <div style={{ marginTop: 10 }}>
          <ErrorBox>{errorMessage(loadError)}</ErrorBox>
          <button
            className="btn sm"
            type="button"
            style={{ marginTop: 8 }}
            onClick={() => {
              void employees.refetch();
              void balances.refetch();
            }}
          >
            {t("retry")}
          </button>
        </div>
      ) : (
        <>
          {(employees.data ?? []).length > 1 ? (
            <select
              value={anyEmployee}
              onChange={(event) => setPickedId(event.target.value)}
              aria-label={t("today_leave_snapshot_employee")}
              style={{ marginTop: 10, width: "100%" }}
            >
              {(employees.data ?? []).map((employee) => (
                <option key={employee.id} value={employee.id}>{employee.full_name}</option>
              ))}
            </select>
          ) : null}
          <div
            className="bar"
            style={{ marginTop: 14 }}
            role="progressbar"
            aria-label={t("today_leave_snapshot")}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={pct}
          >
            <span style={{ width: `${employees.isLoading || balances.isLoading ? 0 : pct}%` }} />
          </div>
          <div className="small muted" style={{ marginTop: 8 }} aria-live="polite">
            {employees.isLoading || balances.isLoading
              ? t("common_loading")
              : mine.length === 0
                ? t("today_no_entitlement")
                : t("today_leave_remaining", { remaining: formatDays(remaining), total: formatDays(total), count: mine.length })}
          </div>
        </>
      )}
      <button
        className="btn sm"
        type="button"
        style={{ marginTop: 12 }}
        disabled={!first || loadFailed}
        title={!first ? t("today_no_employees_year", { year }) : undefined}
        onClick={() => onNavigate("people", first?.id)}
      >
        {t("today_record_leave")}
      </button>
    </section>
  );
}
