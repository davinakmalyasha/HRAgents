import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowRight, CalendarDays, Check, Plus } from "lucide-react";
import { command, formatDate, formatIdr } from "../api";
import type {
  Employee,
  Goal,
  OffboardingPlan,
  PayrollRun,
  ReviewAssignment,
  ReviewCycle,
} from "../types";
import { ErrorBox, Field, Modal, StatusPill } from "../components/ui";
import { useT } from "../i18n";

export function GrowthTab({
  employee,
  onError,
}: {
  employee: Employee;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [cycleName, setCycleName] = useState("");
  const [startsOn, setStartsOn] = useState("2026-07-01");
  const [endsOn, setEndsOn] = useState("2026-12-31");
  const [reviewer, setReviewer] = useState("");
  const [goalTitle, setGoalTitle] = useState("");
  const [busy, setBusy] = useState(false);

  const cycles = useQuery({
    queryKey: ["review-cycles"],
    queryFn: () => command<ReviewCycle[]>("list_review_cycles"),
  });
  const assignments = useQuery({
    queryKey: ["review-assignments"],
    queryFn: () => command<ReviewAssignment[]>("list_review_assignments", { cycle_id: null }),
  });
  const goals = useQuery({
    queryKey: ["goals", employee.id],
    queryFn: () => command<Goal[]>("list_goals", { employee_id: employee.id }),
  });

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["review-cycles"] }),
      queryClient.invalidateQueries({ queryKey: ["review-assignments"] }),
      queryClient.invalidateQueries({ queryKey: ["goals"] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    onError(null);
    try {
      await action();
      await refresh();
    } catch (caught) {
      onError(
        typeof caught === "object" && caught && "message" in caught
          ? String((caught as { message: unknown }).message)
          : String(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  const employeeAssignments = (assignments.data ?? []).filter(
    (assignment) => assignment.employee_id === employee.id,
  );
  const activeCycle = (cycles.data ?? [])[0];

  return (
    <div className="grid" style={{ gap: 18 }}>
      <div>
        <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
          <div style={{ fontWeight: 620 }}>{t("growth_review_cycles")}</div>
          <span className="pill">{t("growth_cycles_count", { count: (cycles.data ?? []).length })}</span>
        </div>
        {(cycles.data ?? []).length === 0 ? (
          <div className="small muted">{t("growth_no_cycle")}</div>
        ) : (
          <div className="card">
            {(cycles.data ?? []).map((cycle) => (
              <div className="list-row" key={cycle.id}>
                <span className="icon-box"><CalendarDays size={15} /></span>
                <div className="grow">
                  <div className="title">{cycle.name}</div>
                  <div className="meta">
                    {formatDate(cycle.starts_on)} → {formatDate(cycle.ends_on)}
                  </div>
                </div>
                <StatusPill
                  tone={cycle.status === "active" ? "ok" : cycle.status === "closed" ? "neutral" : "warn"}
                  label={cycle.status}
                />
                {cycle.status === "draft" ? (
                  <button
                    className="btn sm"
                    disabled={busy}
                    onClick={() =>
                      run(() =>
                        command("set_review_cycle_status", { cycle_id: cycle.id, activate: true }),
                      )
                    }
                  >
                    {t("common_activate")}
                  </button>
                ) : null}
              </div>
            ))}
          </div>
        )}
        <form
          className="form-grid"
          style={{ marginTop: 10 }}
          onSubmit={(event) => {
            event.preventDefault();
            void run(() =>
              command("create_review_cycle", {
                name: cycleName,
                starts_on: startsOn,
                ends_on: endsOn,
              }),
            );
          }}
        >
          <Field label={t("growth_cycle_name")}>
            <input value={cycleName} onChange={(event) => setCycleName(event.target.value)} />
          </Field>
          <Field label={t("growth_reviewer")}>
            <input value={reviewer} onChange={(event) => setReviewer(event.target.value)} />
          </Field>
          <Field label={t("growth_starts")}>
            <input type="date" value={startsOn} onChange={(event) => setStartsOn(event.target.value)} />
          </Field>
          <Field label={t("growth_ends")}>
            <input type="date" value={endsOn} onChange={(event) => setEndsOn(event.target.value)} />
          </Field>
          <div className="span-2 row">
            <button className="btn" type="submit" disabled={busy || !cycleName}>
              <Plus size={14} /> {t("growth_create_cycle")}
            </button>
            <button
              className="btn primary"
              type="button"
              disabled={busy || !activeCycle || !reviewer}
              onClick={() =>
                void run(() =>
                  command("create_review_assignment", {
                    cycle_id: activeCycle?.id,
                    employee_id: employee.id,
                    reviewer_name: reviewer,
                    form: null,
                  }),
                )
              }
            >
              {t("growth_assign_reviewer")}
            </button>
          </div>
        </form>
      </div>

      <div>
        <div style={{ fontWeight: 620, marginBottom: 8 }}>{t("growth_forms_for", { name: employee.full_name })}</div>
        {employeeAssignments.length === 0 ? (
          <div className="small muted">{t("growth_no_assignment")}</div>
        ) : (
          <div className="card">
            {employeeAssignments.map((assignment) => (
              <div className="list-row" key={assignment.id}>
                <div className="grow">
                  <div className="title">{assignment.reviewer_name}</div>
                  <div className="meta">
                    {t("growth_questions", { count: assignment.form.questions.length })} · {assignment.status}
                  </div>
                </div>
                <StatusPill
                  tone={assignment.status === "summarized" ? "ok" : assignment.status === "pending" ? "warn" : "info"}
                  label={assignment.status}
                />
                {assignment.status === "pending" ? (
                  <button
                    className="btn sm"
                    disabled={busy}
                    onClick={() =>
                      run(() =>
                        command("send_review_assignment", { assignment_id: assignment.id }),
                      )
                    }
                  >
                    {t("growth_send_form")}
                  </button>
                ) : null}
                {assignment.status === "sent" ? (
                  <button
                    className="btn sm"
                    disabled={busy}
                    onClick={() => {
                      const text = window.prompt(t("growth_response_prompt"));
                      if (!text || text.trim().length < 10) return;
                      const ratingRaw = window.prompt(t("growth_rating_prompt"), "4");
                      const rating = Number(ratingRaw);
                      if (!Number.isInteger(rating) || rating < 1 || rating > 5) return;
                      void run(() =>
                        command("submit_review_response", {
                          assignment_id: assignment.id,
                          answers: {
                            outcomes: { rating: null, text, yes_no: null },
                            collaboration: { rating, text: null, yes_no: null },
                          },
                        }),
                      );
                    }}
                  >
                    {t("growth_record_response")}
                  </button>
                ) : null}
                {assignment.status === "submitted" ? (
                  <button
                    className="btn sm"
                    disabled={busy}
                    onClick={() => run(() => command("summarize_review", { assignment_id: assignment.id }))}
                  >
                    {t("common_summarize")}
                  </button>
                ) : null}
              </div>
            ))}
          </div>
        )}
      </div>

      <div>
        <div style={{ fontWeight: 620, marginBottom: 8 }}>{t("growth_goals")}</div>
        <div className="card">
          {(goals.data ?? []).map((goal) => (
            <div className="list-row" key={goal.id}>
              <div className="grow">
                <div className="title">{goal.title}</div>
                <div className="bar" style={{ marginTop: 5 }}>
                  <span style={{ width: `${goal.progress_bp / 100}%` }} />
                </div>
              </div>
              <span className="small muted">{(goal.progress_bp / 100).toFixed(0)}%</span>
              <StatusPill tone={goal.status === "completed" ? "ok" : "info"} label={goal.status} />
              {goal.status === "active" ? (
                <button
                  className="btn sm"
                  disabled={busy}
                  onClick={() => {
                    const raw = window.prompt(t("growth_progress_prompt"), String(Math.round(goal.progress_bp / 100)));
                    if (raw === null) return;
                    const percent = Number(raw);
                    if (!Number.isFinite(percent) || percent < 0 || percent > 100) return;
                    void run(() =>
                      command("update_goal_progress", {
                        goal_id: goal.id,
                        progress_bp: Math.round(percent * 100),
                      }),
                    );
                  }}
                >
                  {t("growth_update_progress")}
                </button>
              ) : null}
            </div>
          ))}
          <form
            className="row"
            style={{ padding: 12, borderTop: "1px solid var(--line)" }}
            onSubmit={(event) => {
              event.preventDefault();
              void run(() =>
                command("create_goal", { employee_id: employee.id, title: goalTitle }),
              ).then(() => setGoalTitle(""));
            }}
          >
            <input
              value={goalTitle}
              onChange={(event) => setGoalTitle(event.target.value)}
              placeholder={t("growth_new_goal")}
              style={{ flex: 1, height: 34, border: "1px solid var(--line)", borderRadius: 8, padding: "0 10px" }}
            />
            <button className="btn" type="submit" disabled={busy || !goalTitle}>
              <Plus size={14} /> {t("growth_add_goal")}
            </button>
          </form>
        </div>
      </div>
    </div>
  );
}

export function OffboardingTab({
  employee,
  onError,
}: {
  employee: Employee;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [lastDay, setLastDay] = useState("2026-12-31");
  const [busy, setBusy] = useState(false);
  const [finishOpen, setFinishOpen] = useState(false);

  const plan = useQuery({
    queryKey: ["offboarding", employee.id],
    queryFn: () => command<OffboardingPlan | null>("offboarding_for", { employee_id: employee.id }),
  });
  const runs = useQuery({
    queryKey: ["payroll-runs"],
    queryFn: () => command<PayrollRun[]>("payroll_runs"),
  });

  async function refresh() {
    await queryClient.invalidateQueries({ queryKey: ["offboarding", employee.id] });
    await queryClient.invalidateQueries({ queryKey: ["today"] });
  }

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    onError(null);
    try {
      await action();
      await refresh();
    } catch (caught) {
      onError(
        typeof caught === "object" && caught && "message" in caught
          ? String((caught as { message: unknown }).message)
          : String(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  if (!plan.data) {
    return (
      <div className="empty" style={{ padding: "34px 12px" }}>
        <div className="icon"><ArrowRight size={18} /></div>
        <div style={{ fontWeight: 600, color: "var(--ink)" }}>{t("offboarding_no_plan")}</div>
        <div className="small" style={{ marginTop: 4, marginBottom: 12 }}>
          {t("offboarding_start_body", { name: employee.full_name })}
        </div>
        <div className="row" style={{ justifyContent: "center" }}>
          <input
            type="date"
            value={lastDay}
            onChange={(event) => setLastDay(event.target.value)}
            style={{ height: 34, border: "1px solid var(--line)", borderRadius: 8, padding: "0 8px" }}
          />
          <button
            className="btn primary"
            disabled={busy}
            onClick={() =>
              run(() =>
                command("start_offboarding", { employee_id: employee.id, last_day: lastDay }),
              )
            }
          >
            <Plus size={15} /> {t("offboarding_start")}
          </button>
        </div>
      </div>
    );
  }

  const value = plan.data;
  const done = value.steps.filter((step) => step.status === "done").length;
  return (
    <div className="grid" style={{ gap: 12 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <div>
          <div style={{ fontWeight: 620 }}>{t("offboarding_last_day", { date: formatDate(value.last_day) })}</div>
          <div className="small muted">
            {t("offboarding_steps", {
              done,
              total: value.steps.length,
              state: value.final_pay_run_id ? t("offboarding_recorded") : t("offboarding_not_recorded"),
            })}
          </div>
        </div>
        <StatusPill tone={value.status === "completed" ? "ok" : "info"} label={value.status.replaceAll("_", " ")} />
      </div>
      {value.steps.map((step) => (
        <div className="check-step" key={step.key}>
          <button
            className={`check ${step.status === "done" ? "done" : ""}`}
            disabled={busy || step.status === "done" || value.status === "completed"}
            onClick={() =>
              run(() =>
                command("complete_offboarding_step", {
                  employee_id: employee.id,
                  step_key: step.key,
                }),
              )
            }
            aria-label={t("offboarding_mark_complete", { title: step.title })}
          >
            {step.status === "done" ? <Check size={13} /> : null}
          </button>
          <div style={{ flex: 1 }}>
            <div style={{ fontWeight: 550 }}>{step.title}</div>
            <div className="small muted">{t("offboarding_owner", { name: step.owner })}</div>
          </div>
          <StatusPill tone={step.status === "done" ? "ok" : "neutral"} label={step.status} />
        </div>
      ))}
      <div className="row" style={{ gap: 8 }}>
        <select
          value={value.final_pay_run_id ?? ""}
          onChange={(event) =>
            run(() =>
              command("record_offboarding_final_pay", {
                employee_id: employee.id,
                run_id: event.target.value,
              }),
            )
          }
          style={{ height: 34, border: "1px solid var(--line)", borderRadius: 8, padding: "0 8px", flex: 1 }}
        >
          <option value="">{t("offboarding_record_final")}</option>
          {(runs.data ?? [])
            .filter((run) => run.kind === "final" && run.status === "approved")
            .map((run) => (
            <option key={run.id} value={run.id}>
              {run.kind} {run.period.slice(0, 7)} · {formatIdr(run.totals.net)}
            </option>
          ))}
        </select>
        <button
          className="btn primary"
          disabled={busy || value.status === "completed"}
          onClick={() => setFinishOpen(true)}
        >
          {t("offboarding_finish")}
        </button>
      </div>
      {finishOpen ? (
        <FinishOffboardingDialog
          employee={employee}
          onClose={() => setFinishOpen(false)}
          onFinished={async () => {
            setFinishOpen(false);
            await refresh();
          }}
        />
      ) : null}
    </div>
  );
}

function FinishOffboardingDialog({
  employee,
  onClose,
  onFinished,
}: {
  employee: Employee;
  onClose: () => void;
  onFinished: () => Promise<void>;
}) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      await command("finish_offboarding", { employee_id: employee.id });
      await onFinished();
    } catch (caught) {
      setError(
        typeof caught === "object" && caught && "message" in caught
          ? String((caught as { message: unknown }).message)
          : String(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("offboarding_finish_title", { name: employee.full_name })}
      subtitle={t("offboarding_finish_subtitle")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="finish-offboarding" type="submit" disabled={busy || !password}>
            {busy ? t("offboarding_finishing") : t("offboarding_finish_button")}
          </button>
        </>
      }
    >
      <form id="finish-offboarding" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("offboarding_confirm_password")}>
          <input
            type="password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            autoFocus
          />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}
