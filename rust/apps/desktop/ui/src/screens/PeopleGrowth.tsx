import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowRight, CalendarDays, Check, Plus } from "lucide-react";
import { businessToday, command, formatDate, formatIdr } from "../api";
import { fetchAllPages } from "../paged";
import { usePersistedState } from "../usePersistedState";
import { EmployeePicker } from "../components/EmployeePicker";
import type {
  Employee,
  Goal,
  OffboardingPlan,
  Page,
  PayrollRunSummary,
  ReviewAssignment,
  ReviewCycle,
} from "../types";
import { ConfirmDialog, ErrorBox, Field, Modal, ReasonDialog, StatusPill, PasswordField, errorMessage, useToast } from "../components/ui";
import { useT } from "../i18n";

export function GrowthTab({
  employee,
  onError,
  readOnly = false,
}: {
  employee: Employee;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [cycleName, setCycleName] = useState("");
  const [cycleStart, setCycleStart] = useState(businessToday());
  const [cycleEnd, setCycleEnd] = useState("");
  const [reviewer, setReviewer] = useState<Employee | null>(null);
  const [selectedCycleId, setSelectedCycleId] = usePersistedState("growth:cycle", "");
  const [goalTitle, setGoalTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [respondFor, setRespondFor] = useState<ReviewAssignment | null>(null);
  const [progressFor, setProgressFor] = useState<Goal | null>(null);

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
    if (readOnly) return;
    if (busy) return;
    setBusy(true);
    onError(null);
    try {
      await action();
      await refresh();
    } catch (caught) {
      onError(
        errorMessage(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  const employeeAssignments = (assignments.data ?? []).filter(
    (assignment) => assignment.employee_id === employee.id,
  );
  // Explicit cycle choice wins; otherwise prefer the active cycle over
  // whichever row the store happens to return first.
  const activeCycle =
    (cycles.data ?? []).find((cycle) => cycle.id === selectedCycleId) ??
    (cycles.data ?? []).find((cycle) => cycle.status === "active") ??
    (cycles.data ?? [])[0];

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
                    disabled={busy || readOnly}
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
            if (cycleEnd && cycleEnd < cycleStart) {
              onError(t("growth_cycle_dates"));
              return;
            }
            void run(() =>
              command("create_review_cycle", {
                name: cycleName,
                starts_on: cycleStart,
                ends_on: cycleEnd || cycleStart,
              }),
            );
          }}
        >
          <Field label={t("growth_cycle_name")}>
            <input value={cycleName} onChange={(event) => setCycleName(event.target.value)} required />
          </Field>
          <Field label={t("growth_reviewer")}>
            <EmployeePicker value={reviewer} onChange={setReviewer} />
          </Field>
          {(cycles.data ?? []).length > 1 ? (
            <Field label={t("growth_review_cycles")}>
              <select
                value={activeCycle?.id ?? ""}
                onChange={(event) => setSelectedCycleId(event.target.value)}
                aria-label={t("growth_review_cycles")}
              >
                {(cycles.data ?? []).map((cycle) => (
                  <option key={cycle.id} value={cycle.id}>
                    {cycle.name} ({cycle.status})
                  </option>
                ))}
              </select>
            </Field>
          ) : null}
          <Field label={t("growth_starts")}>
            <input type="date" value={cycleStart} onChange={(event) => setCycleStart(event.target.value)} required />
          </Field>
          <Field label={t("growth_ends")}>
            <input type="date" value={cycleEnd} onChange={(event) => setCycleEnd(event.target.value)} required />
          </Field>
          <div className="span-2 row">
            <button className="btn" type="submit" disabled={busy || readOnly || !cycleName}>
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
                    reviewer_name: reviewer?.full_name ?? "",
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
                    disabled={busy || readOnly}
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
                    disabled={busy || readOnly}
                    onClick={() => setRespondFor(assignment)}
                  >
                    {t("growth_record_response")}
                  </button>
                ) : null}
                {assignment.status === "submitted" ? (
                  <button
                    className="btn sm"
                    disabled={busy || readOnly}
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

      {respondFor ? (
        <ReviewResponseDialog
          assignment={respondFor}
          onClose={() => setRespondFor(null)}
          onSubmit={async (answers) => {
            await command("submit_review_response", { assignment_id: respondFor.id, answers });
            setRespondFor(null);
            toast.ok(t("ui_saved"));
            await refresh();
          }}
        />
      ) : null}
      {progressFor ? (
        <GoalProgressDialog
          goal={progressFor}
          onClose={() => setProgressFor(null)}
          onSubmit={async (percent) => {
            await command("update_goal_progress", {
              goal_id: progressFor.id,
              progress_bp: Math.round(percent * 100),
            });
            setProgressFor(null);
            toast.ok(t("ui_saved"));
            await refresh();
          }}
        />
      ) : null}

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
                  disabled={busy || readOnly}
                  onClick={() => setProgressFor(goal)}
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
              aria-label={t("growth_new_goal")}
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
  readOnly = false,
}: {
  employee: Employee;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [lastDay, setLastDay] = useState(() => businessToday());
  const [busy, setBusy] = useState(false);
  const [finishOpen, setFinishOpen] = useState(false);
  const [skipFor, setSkipFor] = useState<{ key: string; title: string } | null>(null);
  const [pendingFinalRun, setPendingFinalRun] = useState<PayrollRunSummary | null>(null);

  const plan = useQuery({
    queryKey: ["offboarding", employee.id],
    queryFn: () => command<OffboardingPlan | null>("offboarding_for", { employee_id: employee.id }),
  });
  // Final-pay runs are only needed once the plan has reached the
  // final-pay step; querying earlier (or with no plan at all) is waste.
  const finalPayStep = plan.data?.steps.find((step) => step.key === "final_pay");
  const finalPayReady = finalPayStep?.status === "done" || finalPayStep?.status === "skipped";
  const runs = useQuery({
    queryKey: ["payroll-runs"],
    queryFn: () =>
      fetchAllPages<PayrollRunSummary>((limit, offset) =>
        command<Page<PayrollRunSummary>>("payroll_run_summaries_page", { limit, offset }),
      ),
    enabled: finalPayReady,
  });

  async function refresh() {
    await queryClient.invalidateQueries({ queryKey: ["offboarding", employee.id] });
    await queryClient.invalidateQueries({ queryKey: ["today"] });
  }

  async function run(action: () => Promise<unknown>) {
    if (readOnly) return;
    if (busy) return;
    setBusy(true);
    onError(null);
    try {
      await action();
      await refresh();
    } catch (caught) {
      onError(
        errorMessage(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  if (plan.isLoading) {
    return <div className="empty">{t("common_loading")}</div>;
  }
  if (plan.isError) {
    return (
      <div className="grid" style={{ gap: 10 }}>
        <ErrorBox>{errorMessage(plan.error)}</ErrorBox>
        <div>
          <button className="btn sm" type="button" onClick={() => void plan.refetch()}>
            {t("retry")}
          </button>
        </div>
      </div>
    );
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
            aria-label={t("offboarding_last_day", { date: lastDay })}
            value={lastDay}
            onChange={(event) => setLastDay(event.target.value)}
            style={{ height: 34, border: "1px solid var(--line)", borderRadius: 8, padding: "0 8px" }}
          />
          <button
            className="btn primary"
            disabled={busy || readOnly}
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
          <StatusPill tone={step.status === "done" ? "ok" : step.status === "skipped" ? "warn" : "neutral"} label={step.status} />
          {step.status !== "done" && step.status !== "skipped" && value.status !== "completed" ? (
            <button className="btn sm" onClick={() => setSkipFor({ key: step.key, title: step.title })} disabled={busy || readOnly}>
              {t("skip_step")}
            </button>
          ) : null}
        </div>
      ))}
      {skipFor ? (
        <ReasonDialog
          title={t("skip_step_title", { title: skipFor.title })}
          body={t("skip_step_body")}
          confirmLabel={t("skip_step")}
          onClose={() => setSkipFor(null)}
          onSubmit={async (reason) => {
            await run(() =>
              command("skip_offboarding_step", {
                employee_id: employee.id,
                step_key: skipFor.key,
                reason,
              }),
            );
          }}
        />
      ) : null}
      <div className="row" style={{ gap: 8 }}>
        {finalPayReady ? (
          <select
            value={value.final_pay_run_id ?? ""}
            disabled={busy || runs.isLoading || runs.isError}
            onChange={(event) => {
              // The placeholder is not a run id; selecting it back must not call
              // the command with an empty id.
              if (!event.target.value) return;
              const chosen = (runs.data ?? []).find((run) => run.id === event.target.value);
              if (chosen) setPendingFinalRun(chosen);
            }}
            aria-label={t("offboarding_final_pay_label")}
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
        ) : (
          <div className="small muted" style={{ flex: 1 }} aria-live="polite">
            {t("offboarding_final_pay_step_first")}
          </div>
        )}
        <button
          className="btn primary"
          disabled={busy || value.status === "completed"}
          onClick={() => setFinishOpen(true)}
        >
          {t("offboarding_finish")}
        </button>
      </div>
      {finalPayReady && runs.isError ? (
        <ErrorBox>
          {errorMessage(runs.error)}{" "}
          <button className="btn sm" type="button" onClick={() => void runs.refetch()}>
            {t("retry")}
          </button>
        </ErrorBox>
      ) : null}
      {pendingFinalRun ? (
        <ConfirmDialog
          title={t("offboarding_final_pay_confirm_title")}
          body={t("offboarding_final_pay_confirm_body", {
            run: `${pendingFinalRun.period.slice(0, 7)} · ${formatIdr(pendingFinalRun.totals.net)}`,
            name: employee.full_name,
          })}
          confirmLabel={t("offboarding_final_pay_confirm_button")}
          busy={busy}
          onClose={() => setPendingFinalRun(null)}
          onConfirm={() => {
            const runId = pendingFinalRun.id;
            setPendingFinalRun(null);
            void run(() =>
              command("record_offboarding_final_pay", {
                employee_id: employee.id,
                run_id: runId,
              }),
            );
          }}
        />
      ) : null}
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
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      await command("finish_offboarding", { employee_id: employee.id });
      await onFinished();
    } catch (caught) {
      setError(
        errorMessage(caught),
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
          <PasswordField value={password} onChange={setPassword} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function ReviewResponseDialog({
  assignment,
  onClose,
  onSubmit,
}: {
  assignment: ReviewAssignment;
  onClose: () => void;
  onSubmit: (answers: Record<string, { rating: number | null; text: string | null; yes_no: boolean | null }>) => Promise<void>;
}) {
  const t = useT();
  // Unanswered by default: pre-seeding 4★/"yes" fabricated review
  // answers for anyone who submitted without touching a control.
  const [values, setValues] = useState<Record<string, { rating: string; text: string; yes_no: boolean | null }>>(() => {
    const seed: Record<string, { rating: string; text: string; yes_no: boolean | null }> = {};
    for (const question of assignment.form.questions) {
      seed[question.key] = { rating: "", text: "", yes_no: null };
    }
    return seed;
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const missing = assignment.form.questions.filter((question) => {
    if (!question.required) return false;
    const value = values[question.key];
    if (!value) return true;
    if (question.kind === "text") return value.text.trim().length < 2;
    if (question.kind === "rating") {
      const rating = Number(value.rating);
      return !Number.isInteger(rating) || rating < 1 || rating > 5;
    }
    if (question.kind === "yes_no") return value.yes_no === null;
    return false;
  });

  function update(key: string, patch: Partial<{ rating: string; text: string; yes_no: boolean | null }>) {
    setValues((current) => ({ ...current, [key]: { ...current[key], ...patch } }));
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (missing.length > 0) {
      setError(t("growth_answer_required"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const answers: Record<string, { rating: number | null; text: string | null; yes_no: boolean | null }> = {};
      for (const question of assignment.form.questions) {
        const value = values[question.key];
        const ratingValue = Number(value.rating);
        answers[question.key] = {
          rating:
            question.kind === "rating" && Number.isInteger(ratingValue) && ratingValue >= 1 && ratingValue <= 5
              ? ratingValue
              : null,
          text: question.kind === "text" ? value.text.trim() : null,
          yes_no: question.kind === "yes_no" ? value.yes_no : null,
        };
      }
      await onSubmit(answers);
    } catch (caught) {
      setError(
        errorMessage(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("growth_response_title")}
      subtitle={t("growth_response_sub", { reviewer: assignment.reviewer_name })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>{t("cancel")}</button>
          <button className="btn primary" form="review-response-form" type="submit" disabled={busy}>
            {busy ? t("common_saving") : t("growth_submit_response")}
          </button>
        </>
      }
    >
      <form id="review-response-form" onSubmit={submit} className="grid" style={{ gap: 14 }}>
        <div className="small muted">{t("growth_response_hint")}</div>
        {assignment.form.questions.map((question) => (
          <div key={question.key} className="grid" style={{ gap: 6 }}>
            <span className="small" style={{ fontWeight: 600 }}>
              {question.prompt}
              {question.required ? <span style={{ color: "var(--danger)" }}> *</span> : null}
            </span>
            {question.kind === "rating" ? (
              <div className="row" style={{ gap: 6 }} role="radiogroup" aria-label={question.prompt}>
                {[1, 2, 3, 4, 5].map((rating) => (
                  <button
                    key={rating}
                    type="button"
                    role="radio"
                    aria-checked={values[question.key]?.rating === String(rating)}
                    className={`btn sm ${values[question.key]?.rating === String(rating) ? "primary" : ""}`}
                    onClick={() => update(question.key, { rating: String(rating) })}
                  >
                    {rating}
                  </button>
                ))}
                <span className="small faint">{t("growth_rating_scale")}</span>
              </div>
            ) : question.kind === "yes_no" ? (
              <div className="row" style={{ gap: 6 }} role="radiogroup" aria-label={question.prompt}>
                <button
                  type="button"
                  role="radio"
                  aria-checked={values[question.key]?.yes_no === true}
                  className={`btn sm ${values[question.key]?.yes_no === true ? "primary" : ""}`}
                  onClick={() => update(question.key, { yes_no: true })}
                >
                  {t("common_yes")}
                </button>
                <button
                  type="button"
                  role="radio"
                  aria-checked={values[question.key]?.yes_no === false}
                  className={`btn sm ${values[question.key]?.yes_no === false ? "primary" : ""}`}
                  onClick={() => update(question.key, { yes_no: false })}
                >
                  {t("common_no")}
                </button>
              </div>
            ) : (
              <textarea
                value={values[question.key]?.text ?? ""}
                onChange={(event) => update(question.key, { text: event.target.value })}
                rows={3}
                aria-label={question.prompt}
              />
            )}
          </div>
        ))}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function GoalProgressDialog({
  goal,
  onClose,
  onSubmit,
}: {
  goal: Goal;
  onClose: () => void;
  onSubmit: (percent: number) => Promise<void>;
}) {
  const t = useT();
  const [percent, setPercent] = useState(String(Math.round(goal.progress_bp / 100)));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const parsed = Number(percent);
  const valid = Number.isFinite(parsed) && parsed >= 0 && parsed <= 100;

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (!valid) {
      setError(t("growth_progress_range"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await onSubmit(parsed);
    } catch (caught) {
      setError(
        errorMessage(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("growth_progress_title", { title: goal.title })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>{t("cancel")}</button>
          <button className="btn primary" form="goal-progress-form" type="submit" disabled={busy || !valid}>
            {busy ? t("common_saving") : t("common_save_changes")}
          </button>
        </>
      }
    >
      <form id="goal-progress-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <label className="small">
          {t("growth_progress_label")}
          <input
            type="range"
            min={0}
            max={100}
            step={5}
            value={valid ? percent : "0"}
            onChange={(event) => setPercent(event.target.value)}
          />
          <div className="row" style={{ justifyContent: "space-between", marginTop: 4 }}>
            <span className="small faint">0%</span>
            <strong>{valid ? percent : "—"}%</strong>
            <span className="small faint">100%</span>
          </div>
        </label>
        <Field label={t("growth_progress_exact")}>
          <input type="number" min={0} max={100} value={percent} onChange={(event) => setPercent(event.target.value)} />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}
