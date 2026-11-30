import { useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Database,
  LockKeyhole,
  Play,
  ShieldCheck,
  Wallet,
} from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { businessMonthStart, command, formatIdr, isDesktop } from "../api";
import type {
  AnnualReportExport,
  AnnualTaxReconciliation,
  Employee,
  PayrollDecision,
  PayrollInput,
  PayrollPeriodInfo,
  PayrollPreview,
  PayrollPreviewLine,
  PayrollReadiness,
  PayrollRun,
  PayrollView,
  PayslipView,
  RateTable,
  SessionView,
  StatutoryReview,
  StatutoryReviewStatus,
} from "../types";
import { ErrorBox, Field, Modal, StatusPill, errorMessage } from "../components/ui";
import { VirtualList, VirtualTable } from "../components/VirtualList";
import { RateTablesModal } from "../components/RateTables";
import { RecordReviewModal, ReviewIssues, StatutoryPacketDialog } from "../components/StatutoryReview";
import { useT } from "../i18n";
import { useStatusLabel } from "../status";

export function Pay({ session, focusId }: { session: SessionView; focusId?: string }) {
  const t = useT();
  const statusLabel = useStatusLabel();
  const queryClient = useQueryClient();
  const [selectedRun, setSelectedRun] = useState<string | null>(focusId ?? null);
  const [employeeId, setEmployeeId] = useState("");
  const [baseSalary, setBaseSalary] = useState("");
  const [allowances, setAllowances] = useState("0");
  const [serviceMonths, setServiceMonths] = useState("30");
  const [period, setPeriod] = useState(businessMonthStart());
  const [kind, setKind] = useState<PayrollRun["kind"]>("monthly");
  const [approveOpen, setApproveOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [ratesOpen, setRatesOpen] = useState(false);
  const [reviewPacketOpen, setReviewPacketOpen] = useState(false);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [annualOpen, setAnnualOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const employees = useQuery({ queryKey: ["employees"], queryFn: () => command<Employee[]>("list_employees") });
  const runs = useQuery({ queryKey: ["payroll-runs"], queryFn: () => command<PayrollRun[]>("payroll_runs") });
  const tables = useQuery({ queryKey: ["rate-tables"], queryFn: () => command<RateTable[]>("rate_tables") });
  const tableReviews = useQuery({
    queryKey: ["rate-table-review-status"],
    queryFn: () => command<StatutoryReviewStatus[]>("rate_table_review_status"),
  });
  const periodInfo = useQuery({
    queryKey: ["payroll-period-info", period],
    queryFn: () => command<PayrollPeriodInfo>("payroll_period_info", { period }),
  });

  useEffect(() => {
    if (focusId) setSelectedRun(focusId);
  }, [focusId]);

  const activeRun = useMemo(() => {
    const list = runs.data ?? [];
    return list.find((run) => run.id === selectedRun) ?? list[0] ?? null;
  }, [runs.data, selectedRun]);

  const required = new Set(["bpjs_kesehatan", "bpjs_ketenagakerjaan_jht", "bpjs_ketenagakerjaan_jp", "bpjs_jkk", "bpjs_jkm", "pph21_ter", "pph21_ptkp"]);
  const verifiedTables = (tables.data ?? []).filter((table) => table.verified && required.has(table.kind)).length;
  const reviewedTables = (tables.data ?? []).filter((table) => {
    const review = tableReviews.data?.find((item) => item.subject_id === table.id);
    return table.verified && required.has(table.kind) && review?.reviewed;
  }).length;

  async function seedRates() {
    setBusy(true);
    setError(null);
    try {
      await command("seed_demo_rate_tables", { effective_from: "2026-01-01" });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["rate-tables"] }),
        queryClient.invalidateQueries({ queryKey: ["today"] }),
      ]);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  function reviewCompany() {
    setError(null);
    setPreviewOpen(true);
  }

  async function compute(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const employee = (employees.data ?? []).find((item) => item.id === employeeId) ?? employees.data?.[0];
      if (!employee) throw new Error("Add an employee first");
      const rupiah = (value: string) => Math.round(Number(value) * 100);
      const input: PayrollInput = {
        employee_id: employee.id,
        employee_name: employee.full_name,
        base_salary: rupiah(baseSalary),
        fixed_allowances: rupiah(allowances),
        variable_allowances: 0,
        additional_allowance: 0,
        overtime_minutes: 0,
        absence_days: 0,
        working_days: periodInfo.data?.working_days ?? 0,
        bonus: 0,
        other_deductions: 0,
        loan_deduction: 0,
        service_months: Number(serviceMonths),
        severance_pay: 0,
        unused_leave_days_x2: 0,
        leave_payout_per_day: 0,
        leave_payout_divisor_days: 30,
        thr_pph21_withhold: true,
        note: null,
      };
      const view = await command<PayrollView>("compute_payroll", {
        kind,
        period,
        inputs: [input],
      });
      setSelectedRun(view.run.id);
      if (view.blocking > 0) {
        setError(`${view.blocking} blocking anomaly(ies). Resolve them before sign-off.`);
      }
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["payroll-runs"] }),
        queryClient.invalidateQueries({ queryKey: ["today"] }),
        queryClient.invalidateQueries({ queryKey: ["approvals"] }),
      ]);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_pay")}</h1>
          <p>{t("pay_subtitle")}</p>
        </div>
        <div className="page-actions">
          <button className="btn sm" onClick={() => setAnnualOpen(true)}>
            <ShieldCheck size={13} /> {t("pay_reconciliation")}
          </button>
          <button className="btn sm" onClick={() => setRatesOpen(true)}>
            <Database size={13} /> {t("pay_rate_tables")}
          </button>
          <button className="btn sm" onClick={() => setReviewPacketOpen(true)}>
            <ShieldCheck size={13} /> {t("review_export_packet")}
          </button>
          <span className={`pill ${reviewedTables >= 7 ? "ok" : "warn"}`}>
            {reviewedTables >= 7 ? <CheckCircle2 size={11} /> : <AlertTriangle size={11} />}
            {reviewedTables >= 7 ? t("review_ready") : t("review_blocked", { count: 7 - reviewedTables })}
          </span>
        </div>
      </div>

      {error ? <ErrorBox>{error}</ErrorBox> : null}

      {verifiedTables < 7 ? (
        <div className="notice" style={{ marginBottom: 16 }}>
          <Database size={15} />
          <div style={{ flex: 1 }}>
            {t("pay_tables_notice")}
          </div>
          <div className="row" style={{ gap: 6 }}>
            <button className="btn sm" onClick={() => setRatesOpen(true)}>
              {t("pay_enter_rates")}
            </button>
            <button className="btn ghost sm" onClick={seedRates} disabled={busy}>
              {t("pay_load_demo")}
            </button>
          </div>
        </div>
      ) : reviewedTables < 7 ? (
        <div className="notice" style={{ marginBottom: 16 }}>
          <ShieldCheck size={15} />
          <div style={{ flex: 1 }}>{t("review_attestation")}</div>
          <div className="row" style={{ gap: 6 }}>
            <button className="btn sm" onClick={() => setRatesOpen(true)}>{t("review_record")}</button>
            <button className="btn ghost sm" onClick={() => setReviewPacketOpen(true)}>{t("review_export_packet")}</button>
          </div>
        </div>
      ) : null}

      <div className="split">
        <div className="grid" style={{ alignContent: "start" }}>
          <section className="card">
            <div className="card-head">
              <h2>{t("pay_new_run")}</h2>
              <span className="sub">{t("pay_new_run_sub")}</span>
              <button className="btn primary" style={{ marginLeft: "auto" }} onClick={reviewCompany} disabled={busy}>
                {t("pay_review_run")}
              </button>
            </div>
            <form className="card-pad grid" style={{ gap: 12 }} onSubmit={compute}>
              <Field label={t("common_employee")}>
                <select value={employeeId || employees.data?.[0]?.id || ""} onChange={(event) => setEmployeeId(event.target.value)}>
                  {(employees.data ?? []).map((employee) => (
                    <option key={employee.id} value={employee.id}>{employee.full_name}</option>
                  ))}
                </select>
              </Field>
              <div className="form-grid">
                <Field label={t("pay_base_salary")}>
                  <input type="number" value={baseSalary} onChange={(event) => setBaseSalary(event.target.value)} />
                </Field>
                <Field label={t("pay_fixed_allow")}>
                  <input type="number" value={allowances} onChange={(event) => setAllowances(event.target.value)} />
                </Field>
                <Field label={t("pay_service_months")}>
                  <input type="number" value={serviceMonths} onChange={(event) => setServiceMonths(event.target.value)} />
                </Field>
                <Field label={t("pay_kind")}>
                  <select value={kind} onChange={(event) => setKind(event.target.value as PayrollRun["kind"])}>
                    <option value="monthly">{t("pay_kind_monthly")}</option>
                    <option value="thr">{t("pay_kind_thr")}</option>
                    <option value="final">{t("pay_kind_final")}</option>
                    <option value="adjustment">{t("pay_kind_adjustment")}</option>
                  </select>
                </Field>
                <Field label={t("pay_period")} span>
                  <input type="date" value={period} onChange={(event) => setPeriod(event.target.value)} />
                </Field>
              </div>
              <div className="notice">
                <AlertTriangle size={15} />
                <div>
                  {t("pay_manual_notice")}
                </div>
              </div>
              <button className="btn" type="submit" disabled={busy || !baseSalary || verifiedTables < 7 || !periodInfo.data || ((kind === "monthly" || kind === "final") && reviewedTables < 7)}>
                <Play size={15} /> {busy ? t("pay_computing") : t("pay_compute_manual")}
              </button>
              <div className="small faint">
                {t("pay_integer_note")}
              </div>
            </form>
          </section>

          <section className="card" style={{ overflow: "hidden" }}>
            <div className="card-head">
              <h2>{t("pay_runs")}</h2>
              <span className="sub">{(runs.data ?? []).length}</span>
            </div>
            {(runs.data ?? []).length === 0 ? (
              <div className="empty"><div className="small">{t("pay_no_runs")}</div></div>
            ) : (
              <VirtualList
                items={runs.data ?? []}
                getKey={(run) => run.id}
                ariaLabel={t("pay_runs_aria")}
                height={300}
                estimateSize={62}
                renderRow={(run) => (
                  <button
                    className="list-row"
                    style={{
                      width: "100%",
                      border: 0,
                      borderBottom: "1px solid var(--line)",
                      background: activeRun?.id === run.id ? "var(--surface-muted)" : "transparent",
                      textAlign: "left",
                      cursor: "pointer",
                    }}
                    onClick={() => setSelectedRun(run.id)}
                  >
                    <span className="icon-box"><Wallet size={15} /></span>
                    <span className="grow">
                      <span className="title" style={{ display: "block" }}>{t("pay_run_line", { kind: statusLabel(run.kind), period: run.period.slice(0, 7) })}</span>
                      <span className="meta" style={{ display: "block" }}>{t("pay_run_meta", { count: run.totals.employees, net: formatIdr(run.totals.net) })}</span>
                    </span>
                    <StatusPill
                      tone={run.status === "approved" ? "ok" : run.status === "computed" ? "info" : "neutral"}
                      label={run.status}
                    />
                  </button>
                )}
              />
            )}
          </section>
        </div>

        <section className="card">
          {activeRun ? (
            <RunDetail
              run={activeRun}
              onApprove={() => setApproveOpen(true)}
              onExport={() => setExportOpen(true)}
              busy={busy}
            />
          ) : (
            <div className="empty" style={{ padding: "70px 24px" }}>
              <div className="icon"><Wallet size={18} /></div>
              <div style={{ fontWeight: 600, color: "var(--ink)" }}>{t("pay_no_run_selected")}</div>
              <div className="small" style={{ marginTop: 4 }}>{t("pay_no_run_body")}</div>
            </div>
          )}
        </section>
      </div>

      {ratesOpen ? <RateTablesModal onClose={() => setRatesOpen(false)} /> : null}
      {reviewPacketOpen ? <StatutoryPacketDialog onClose={() => setReviewPacketOpen(false)} /> : null}
      {annualOpen ? <AnnualTaxModal onClose={() => setAnnualOpen(false)} /> : null}

      {previewOpen ? (
        <PreviewDialog
          kind={kind}
          period={period}
          onClose={() => setPreviewOpen(false)}
          onComputed={async (view) => {
            setPreviewOpen(false);
            setSelectedRun(view.run.id);
            if (view.blocking > 0) {
              setError(`${view.blocking} blocking anomaly(ies). Resolve them before sign-off.`);
            }
            await Promise.all([
              queryClient.invalidateQueries({ queryKey: ["payroll-runs"] }),
              queryClient.invalidateQueries({ queryKey: ["today"] }),
              queryClient.invalidateQueries({ queryKey: ["approvals"] }),
            ]);
          }}
        />
      ) : null}

      {exportOpen && activeRun ? (
        <ExportDialog
          run={activeRun}
          onClose={() => setExportOpen(false)}
        />
      ) : null}

      {approveOpen && activeRun ? (
        <ApproveDialog
          run={activeRun}
          session={session}
          onClose={() => setApproveOpen(false)}
          onApproved={async () => {
            setApproveOpen(false);
            await Promise.all([
              queryClient.invalidateQueries({ queryKey: ["payroll-runs"] }),
              queryClient.invalidateQueries({ queryKey: ["today"] }),
              queryClient.invalidateQueries({ queryKey: ["approvals"] }),
            ]);
          }}
        />
      ) : null}
    </>
  );
}

function useWideTable(): boolean {
  const [wide, setWide] = useState(() =>
    typeof window === "undefined" ? true : window.matchMedia("(min-width: 1401px)").matches,
  );
  useEffect(() => {
    const query = window.matchMedia("(min-width: 1401px)");
    const update = () => setWide(query.matches);
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return wide;
}

function RunDetail({
  run,
  onApprove,
  onExport,
  busy,
}: {
  run: PayrollRun;
  onApprove: () => void;
  onExport: () => void;
  busy: boolean;
}) {
  const t = useT();
  const statusLabel = useStatusLabel();
  const wideTable = useWideTable();
  const blocking = run.anomalies.filter((anomaly) => anomaly.severity === "error").length;
  const [payslipFor, setPayslipFor] = useState<string | null>(null);
  const [resolveCode, setResolveCode] = useState<{ code: string; employeeId: string | null } | null>(null);
  const [reviewOpen, setReviewOpen] = useState(false);
  const queryClient = useQueryClient();
  const readiness = useQuery({
    queryKey: ["payroll-readiness", run.id],
    queryFn: () => command<PayrollReadiness>("payroll_readiness", { run_id: run.id }),
  });
  return (
    <>
      <div className="card-pad" style={{ borderBottom: "1px solid var(--line)" }}>
        <div className="row" style={{ alignItems: "flex-start" }}>
          <div>
            <div className="row" style={{ gap: 8 }}>
              <h2 style={{ margin: 0, fontSize: 20, letterSpacing: "-0.03em" }}>
                {statusLabel(run.kind)} · {run.period.slice(0, 7)}
              </h2>
              <StatusPill tone={run.status === "approved" ? "ok" : "info"} label={run.status} />
            </div>
            <div className="muted" style={{ marginTop: 3 }}>
              {t("pay_run_meta", { count: run.totals.employees, net: formatIdr(run.totals.net) })} · {t("pay_lines", { count: run.lines.length })}
            </div>
          </div>
          <div style={{ marginLeft: "auto", textAlign: "right" }}>
            <div className="small faint">{t("pay_net_pay")}</div>
            <div style={{ fontSize: 23, fontWeight: 650, letterSpacing: "-0.03em" }}>{formatIdr(run.totals.net)}</div>
          </div>
        </div>
        <div className="grid three-col" style={{ marginTop: 16 }}>
          <MiniStat label={t("pay_gross")} value={formatIdr(run.totals.gross)} />
          <MiniStat label={t("pay_employee_deductions")} value={formatIdr(run.totals.employee_deductions)} />
          <MiniStat label={t("pay_employer_cost")} value={formatIdr(run.totals.employer_cost)} />
        </div>
        <div className="row" style={{ marginTop: 15, gap: 8 }}>
          <button className="btn primary" onClick={onApprove} disabled={busy || run.status !== "computed" || blocking > 0 || (readiness.data?.reviews.length ?? 0) > 0}>
            <LockKeyhole size={14} /> {t("pay_sign_off")}
          </button>
          {run.kind === "final" && (readiness.data?.reviews.length ?? 0) > 0 ? (
            <button className="btn" onClick={() => setReviewOpen(true)} disabled={busy}>
              <ShieldCheck size={14} /> {t("review_record")}
            </button>
          ) : null}
          <button className="btn" onClick={onExport} disabled={busy}>
            {t("pay_export_packet")}
          </button>
          <span className="small faint" style={{ marginLeft: "auto" }}>
            {readiness.data
              ? readiness.data.ready
                ? t("pay_ready")
                : t("pay_must_fix", { count: readiness.data.blocking })
              : blocking > 0 ? t("pay_blocking", { count: blocking }) : t("pay_no_blocking")}
          </span>
        </div>
      </div>

      {readiness.data && readiness.data.reviews.length > 0 ? (
        <div className="card-pad" style={{ borderBottom: "1px solid var(--line)" }}>
          <ReviewIssues issues={readiness.data.reviews} />
        </div>
      ) : null}

      {run.anomalies.length > 0 ? (
        <div className="card-pad" style={{ borderBottom: "1px solid var(--line)" }}>
          <div style={{ fontWeight: 600, marginBottom: 7 }}>{t("pay_anomalies")}</div>
          <div className="grid" style={{ gap: 7 }}>
            {run.anomalies.map((anomaly, index) => (
              <div
                key={`${anomaly.code}-${index}`}
                className="row"
                style={{ alignItems: "flex-start", gap: 8, fontSize: 12.5, color: anomaly.severity === "error" ? "var(--danger)" : "var(--warning)" }}
              >
                <AlertTriangle size={14} style={{ marginTop: 2, flex: "0 0 auto" }} />
                <div className="grow">
                  <span className="mono">{anomaly.code}</span> · {anomaly.detail}
                </div>
                {anomaly.severity === "error" ? (
                  <button className="btn sm" onClick={() => setResolveCode({ code: anomaly.code, employeeId: anomaly.employee_id })}>
                    {t("pay_resolve")}
                  </button>
                ) : null}
              </div>
            ))}
          </div>
        </div>
      ) : null}

      <VirtualTable
        items={run.lines}
        getKey={(line) => line.employee_id}
        ariaLabel={`${run.kind} ${t("pay_runs_aria").toLowerCase()}`}
        gridTemplateColumns={
          wideTable
            ? "minmax(0, 1.1fr) repeat(5, minmax(112px, 1fr)) minmax(56px, 0.5fr)"
            : "minmax(0, 1.1fr) repeat(4, minmax(110px, 1fr)) minmax(52px, 0.5fr)"
        }
        minWidth={wideTable ? 760 : 640}
        height={360}
        estimateSize={58}
        headers={[
          { label: t("pay_employee") },
          { label: t("pay_gross"), className: "num" },
          // Below ~1400px the BPJS column folds into deductions so the net
          // figure never sits past the card edge; the payslip still itemises it.
          ...(wideTable ? [{ label: t("pay_bpjs"), className: "num" }] : []),
          { label: t("pay_pph21"), className: "num" },
          { label: t("pay_deductions"), className: "num" },
          { label: t("pay_net"), className: "num" },
          { label: t("pay_payslip"), className: "num" },
        ]}
        renderCells={(line) => [
          <div>
            <div style={{ fontWeight: 550 }}>{line.employee_name}</div>
            <div className="small muted">{t("pay_base", { amount: formatIdr(line.base_salary) })}</div>
          </div>,
          formatIdr(line.gross),
          ...(wideTable
            ? [
                formatIdr(
                  line.bpjs_kesehatan_employee + line.bpjs_jht_employee + line.bpjs_jp_employee,
                ),
              ]
            : []),
          formatIdr(line.pph21),
          formatIdr(line.total_deductions),
          <span style={{ fontWeight: 650 }}>{formatIdr(line.net)}</span>,
          <button
            className="btn ghost sm"
            onClick={() => setPayslipFor(line.employee_id)}
            aria-label={t("pay_view_payslip_aria", { name: line.employee_name })}
          >
            {t("pay_view")}
          </button>,
        ]}
      />

      <div className="card-pad small muted" style={{ borderTop: "1px solid var(--line)" }}>
        <span className="row" style={{ gap: 6 }}>
          <ShieldCheck size={13} /> {t("pay_no_payment_notice")}
        </span>
      </div>

      {resolveCode ? (
        <ResolveAnomalyModal
          runId={run.id}
          code={resolveCode.code}
          employeeId={resolveCode.employeeId}
          employeeName={
            run.lines.find((line) => line.employee_id === resolveCode.employeeId)?.employee_name ?? null
          }
          onClose={() => setResolveCode(null)}
          onResolved={async () => {
            setResolveCode(null);
            await Promise.all([
              queryClient.invalidateQueries({ queryKey: ["payroll-runs"] }),
              queryClient.invalidateQueries({ queryKey: ["payroll-readiness", run.id] }),
              queryClient.invalidateQueries({ queryKey: ["today"] }),
            ]);
          }}
        />
      ) : null}

      {payslipFor ? (
        <PayslipModal
          runId={run.id}
          employeeId={payslipFor}
          onClose={() => setPayslipFor(null)}
        />
      ) : null}
      {reviewOpen ? (
        <RecordReviewModal
          subject={{ kind: "payroll_run", id: run.id, scope: "final_settlement", label: t("review_final_run") }}
          onClose={() => setReviewOpen(false)}
          onRecorded={() => {
            void queryClient.invalidateQueries({ queryKey: ["payroll-readiness", run.id] });
            void queryClient.invalidateQueries({ queryKey: ["payroll-runs"] });
          }}
        />
      ) : null}
    </>
  );
}

function ResolveAnomalyModal({
  runId,
  code,
  employeeId,
  employeeName,
  onClose,
  onResolved,
}: {
  runId: string;
  code: string;
  employeeId: string | null;
  employeeName: string | null;
  onClose: () => void;
  onResolved: () => Promise<void>;
}) {
  const t = useT();
  const [note, setNote] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      await command("resolve_payroll_anomaly", { run_id: runId, code, employee_id: employeeId, note });
      await onResolved();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("pay_resolve_title")}
      subtitle={employeeName ?? t("pay_resolve_subtitle")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="resolve-anomaly" type="submit" disabled={busy || note.trim().length < 10 || !password}>
            {busy ? t("pay_recording") : t("pay_record_exception")}
          </button>
        </>
      }
    >
      <form id="resolve-anomaly" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <ShieldCheck size={15} />
          <div>
            {t("pay_resolve_notice", { code })}
          </div>
        </div>
        <Field label={t("common_reason")} hint={t("pay_reason_hint")}>
          <textarea value={note} onChange={(event) => setNote(event.target.value)} autoFocus />
        </Field>
        <Field label={t("offboarding_confirm_password")}>
          <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoComplete="current-password" />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function PayslipModal({
  runId,
  employeeId,
  onClose,
}: {
  runId: string;
  employeeId: string;
  onClose: () => void;
}) {
  const t = useT();
  const payslip = useQuery({
    queryKey: ["payslip", runId, employeeId],
    queryFn: () => command<PayslipView>("payslip", { run_id: runId, employee_id: employeeId }),
  });
  const data = payslip.data;
  return (
    <Modal
      title={t("pay_payslip_title")}
      subtitle={data ? t("pay_payslip_subtitle", { kind: data.kind, period: data.period.slice(0, 7) }) : t("pay_loading_payslip")}
      onClose={onClose}
      wide
    >
      {payslip.isLoading ? <div className="empty">{t("pay_loading_payslip_body")}</div> : null}
      {payslip.isError ? <ErrorBox>{errorMessage(payslip.error)}</ErrorBox> : null}
      {data ? (
        <div className="grid" style={{ gap: 16 }}>
          <div className="row" style={{ alignItems: "flex-start", gap: 12 }}>
            <div>
              <div className="small faint">{data.company ?? t("pay_company")}</div>
              <div style={{ fontSize: 19, fontWeight: 650, letterSpacing: "-0.02em" }}>
                {data.employee_name}
              </div>
              <div className="small muted">
                {[data.employee_no, data.job_title].filter(Boolean).join(" · ") || t("pay_employee_fallback")}
              </div>
            </div>
            <div style={{ marginLeft: "auto", textAlign: "right" }}>
              <StatusPill
                tone={data.status === "approved" ? "ok" : data.status === "computed" ? "info" : "neutral"}
                label={data.status}
              />
              <div className="small faint" style={{ marginTop: 4 }}>
                {data.kind} · {data.period.slice(0, 7)}
              </div>
            </div>
          </div>

          <PayslipSection title={t("pay_earnings")} items={data.earnings} total={data.gross} totalLabel={t("pay_gross_pay")} />
          <PayslipSection
            title={t("pay_employee_deductions")}
            items={data.deductions}
            total={data.total_deductions}
            totalLabel={t("pay_total_deductions")}
          />

          <div className="row" style={{ borderTop: "1px solid var(--line)", paddingTop: 12, justifyContent: "space-between" }}>
            <div style={{ fontWeight: 650 }}>{t("pay_take_home")}</div>
            <div style={{ fontWeight: 700, fontSize: 18 }}>{formatIdr(data.net)}</div>
          </div>

          <div>
            <div className="small faint" style={{ marginBottom: 6, textTransform: "uppercase", letterSpacing: "0.06em", fontSize: 10.5 }}>
              {t("pay_employer_contrib")}
            </div>
            {data.employer_contributions.length === 0 ? (
              <div className="small muted">{t("pay_no_employer_contrib")}</div>
            ) : (
              data.employer_contributions.map((item) => (
                <div className="row small" key={item.label} style={{ justifyContent: "space-between", padding: "3px 0" }}>
                  <span className="muted">{item.label}</span>
                  <span className="mono">{formatIdr(item.amount)}</span>
                </div>
              ))
            )}
            <div className="row small" style={{ justifyContent: "space-between", borderTop: "1px solid var(--line)", marginTop: 6, paddingTop: 6, fontWeight: 600 }}>
              <span>{t("pay_employer_cost")}</span>
              <span className="mono">{formatIdr(data.employer_cost)}</span>
            </div>
          </div>

          {data.notes.length > 0 ? (
            <div>
              <div className="small faint" style={{ marginBottom: 4 }}>{t("pay_notes")}</div>
              {data.notes.map((note) => (
                <div className="small muted" key={note}>· {note}</div>
              ))}
            </div>
          ) : null}

          <div className="small faint">
            {t("pay_reconciled_note")}
          </div>
        </div>
      ) : null}
    </Modal>
  );
}

function PayslipSection({
  title,
  items,
  total,
  totalLabel,
}: {
  title: string;
  items: { label: string; amount: number }[];
  total: number;
  totalLabel: string;
}) {
  const t = useT();
  return (
    <div>
      <div className="small faint" style={{ marginBottom: 6, textTransform: "uppercase", letterSpacing: "0.06em", fontSize: 10.5 }}>
        {title}
      </div>
      {items.length === 0 ? (
        <div className="small muted">{t("pay_none_line")}</div>
      ) : (
        items.map((item) => (
          <div className="row small" key={item.label} style={{ justifyContent: "space-between", padding: "3px 0" }}>
            <span className="muted">{item.label}</span>
            <span className="mono">{formatIdr(item.amount)}</span>
          </div>
        ))
      )}
      <div className="row small" style={{ justifyContent: "space-between", borderTop: "1px solid var(--line)", marginTop: 6, paddingTop: 6, fontWeight: 600 }}>
        <span>{totalLabel}</span>
        <span className="mono">{formatIdr(total)}</span>
      </div>
    </div>
  );
}

function MiniStat({ label, value }: { label: string; value: string }) {
  return (
    <div className="card card-pad" style={{ boxShadow: "none" }}>
      <div className="small faint">{label}</div>
      <div style={{ fontWeight: 620, marginTop: 3 }}>{value}</div>
    </div>
  );
}

function ApproveDialog({
  run,
  session,
  onClose,
  onApproved,
}: {
  run: PayrollRun;
  session: SessionView;
  onClose: () => void;
  onApproved: () => Promise<void>;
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
      await command("approve_payroll", { run_id: run.id });
      await onApproved();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("pay_approve_title")}
      subtitle={t("pay_approve_subtitle", { kind: run.kind, period: run.period.slice(0, 7), count: run.totals.employees })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="approve-form" type="submit" disabled={busy || !password}>
            {busy ? t("pay_signing") : t("pay_approve_freeze")}
            <ArrowRight size={15} />
          </button>
        </>
      }
    >
      <form id="approve-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <LockKeyhole size={15} />
          <div>
            {t("pay_approve_notice", { name: session.display_name })}
          </div>
        </div>
        <div className="detail-grid">
          <div className="fact"><div className="k">{t("pay_gross")}</div><div className="v">{formatIdr(run.totals.gross)}</div></div>
          <div className="fact"><div className="k">{t("pay_net")}</div><div className="v">{formatIdr(run.totals.net)}</div></div>
        </div>
        <Field label={t("offboarding_confirm_password")}>
          <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

type DecisionDraft = {
  deduct: number;
  overtime: number;
  bonus: number;
  additional: number;
  other: number;
  loan: number;
  loanId: string | null;
  severance: number;
  unusedLeaveX2: number;
  leavePerDay: number;
  divisor: number;
  note: string;
};

function draftFor(line: PayrollPreviewLine, kind: PayrollRun["kind"]): DecisionDraft {
  return {
    deduct: 0,
    overtime: 0,
    bonus: 0,
    additional: 0,
    other: 0,
    loan: 0,
    loanId: line.active_loan_id,
    severance: kind === "final" ? line.suggested_severance : 0,
    unusedLeaveX2: kind === "final" ? line.unused_leave_x2 : 0,
    leavePerDay: kind === "final" ? line.leave_payout_per_day : 0,
    divisor: line.input.leave_payout_divisor_days || 30,
    note: "",
  };
}

function PreviewDialog({
  kind,
  period,
  onClose,
  onComputed,
}: {
  kind: PayrollRun["kind"];
  period: string;
  onClose: () => void;
  onComputed: (view: PayrollView) => Promise<void>;
}) {
  const t = useT();
  const preview = useQuery({
    queryKey: ["payroll-preview", period],
    queryFn: () => command<PayrollPreview>("payroll_preview", { period }),
  });
  const thrReview = useQuery({
    queryKey: ["thr-policy-review"],
    queryFn: () => command<StatutoryReviewStatus>("thr_policy_review_status"),
    enabled: kind === "thr",
  });
  const data = preview.data;
  const [drafts, setDrafts] = useState<Record<string, DecisionDraft>>({});
  const [policy, setPolicy] = useState<"no_absence_proration" | "prorate_by_absence">("no_absence_proration");
  const [policyPassword, setPolicyPassword] = useState("");
  const [policyBusy, setPolicyBusy] = useState(false);
  const [pphWithhold, setPphWithhold] = useState(true);
  const [pphPassword, setPphPassword] = useState("");
  const [pphBusy, setPphBusy] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [thrReviewOpen, setThrReviewOpen] = useState(false);

  useEffect(() => {
    if (!data) return;
    setDrafts((current) => {
      const next = { ...current };
      for (const line of data.lines) {
        if (!next[line.input.employee_id]) {
          next[line.input.employee_id] = draftFor(line, kind);
        }
      }
      return next;
    });
    setPolicy(data.thr_policy);
    setPphWithhold(data.thr_pph21_withhold);
  }, [data, kind]);

  function update(employeeId: string, field: keyof DecisionDraft, value: number | string | null) {
    setDrafts((current) => ({
      ...current,
      [employeeId]: {
        ...(current[employeeId] ?? draftFor(data!.lines.find((line) => line.input.employee_id === employeeId)!, kind)),
        [field]: value,
      },
    }));
  }

  async function confirmPolicy() {
    setPolicyBusy(true);
    setError(null);
    try {
      await command("reauth", { password: policyPassword });
      await command("set_thr_policy", { policy });
      setPolicyPassword("");
      await preview.refetch();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setPolicyBusy(false);
    }
  }

  async function confirmPphPolicy() {
    setPphBusy(true);
    setError(null);
    try {
      await command("reauth", { password: pphPassword });
      await command("set_thr_pph21_policy", { withhold: pphWithhold });
      setPphPassword("");
      await preview.refetch();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setPphBusy(false);
    }
  }

  async function compute(event: React.FormEvent) {
    event.preventDefault();
    if (!data) return;
    setBusy(true);
    setError(null);
    try {
      const decisions: PayrollDecision[] = data.lines.map((line) => {
        const draft = drafts[line.input.employee_id] ?? draftFor(line, kind);
        const deduct = Number(draft.deduct);
        const overtime = Number(draft.overtime);
        if (!Number.isInteger(deduct) || deduct < 0 || deduct > line.missing_checkin_x2) {
          throw new Error(`${line.input.employee_name}: deduct between 0 and ${line.missing_checkin_x2} half-day(s).`);
        }
        if (!Number.isInteger(overtime) || overtime < 0 || overtime > line.proposed_overtime_minutes) {
          throw new Error(`${line.input.employee_name}: overtime must be between 0 and ${line.proposed_overtime_minutes} minutes.`);
        }
        if (!Number.isInteger(draft.unusedLeaveX2) || draft.unusedLeaveX2 < 0 || draft.unusedLeaveX2 > line.unused_leave_x2) {
          throw new Error(`${line.input.employee_name}: unused leave must be between 0 and ${line.unused_leave_x2} half-day(s).`);
        }
        if (kind !== "final" && (draft.severance > 0 || draft.unusedLeaveX2 > 0 || draft.leavePerDay > 0)) {
          throw new Error(`${line.input.employee_name}: severance and leave payout are only allowed on a final settlement.`);
        }
        const manual =
          deduct > 0 ||
          overtime > 0 ||
          draft.bonus > 0 ||
          draft.additional > 0 ||
          draft.other > 0 ||
          draft.loan > 0 ||
          draft.severance > 0 ||
          draft.unusedLeaveX2 > 0 ||
          draft.leavePerDay > 0;
        if (manual && draft.note.trim().length < 10) {
          throw new Error(`${line.input.employee_name}: enter a reason of at least 10 characters for every manual input.`);
        }
        if (draft.loan > 0 && !draft.loanId) {
          throw new Error(`${line.input.employee_name}: select the loan that this deduction repays.`);
        }
        if (draft.loan > line.loan_outstanding) {
          throw new Error(`${line.input.employee_name}: the loan deduction exceeds the outstanding balance.`);
        }
        return {
          employee_id: line.input.employee_id,
          deduct_missing_checkin_x2: deduct,
          approved_overtime_minutes: overtime,
          bonus: draft.bonus,
          additional_allowance: draft.additional,
          other_deductions: draft.other,
          loan_deduction: draft.loan,
          loan_id: draft.loan > 0 ? draft.loanId : null,
          severance_pay: draft.severance,
          unused_leave_days_x2: draft.unusedLeaveX2,
          leave_payout_per_day: draft.leavePerDay,
          leave_payout_divisor_days: draft.divisor,
          note: draft.note.trim(),
        };
      });
      const view = await command<PayrollView>("compute_payroll_from_preview", { kind, period, decisions });
      await onComputed(view);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const thrNeedsPolicy =
    kind === "thr" &&
    Boolean(data) &&
    (!data?.thr_policy_confirmed || !data?.thr_pph21_confirmed);
  const reviewBlocking = kind === "thr"
    ? Boolean(thrReview.data && !thrReview.data.reviewed)
    : Boolean(data && !data.review_ready);

  return (
    <>
    <Modal
      title={t("pay_preview_title")}
      subtitle={t("pay_preview_subtitle", { period: period.slice(0, 7) })}
      onClose={onClose}
      wide
      footer={
        <>
          <button className="btn" type="button" onClick={onClose}>{t("cancel")}</button>
          <button
            className="btn primary"
            form="payroll-preview-form"
            type="submit"
            disabled={busy || !data || thrNeedsPolicy || reviewBlocking}
          >
            {busy ? t("pay_computing") : t("pay_compute_confirmed")}
          </button>
        </>
      }
    >
      <form id="payroll-preview-form" onSubmit={compute} className="grid" style={{ gap: 12 }}>
        {preview.isLoading ? <div className="empty">{t("pay_loading_preview")}</div> : null}
        {preview.isError ? <ErrorBox>{errorMessage(preview.error)}</ErrorBox> : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {data ? (
          <>
            <div className="small muted">
              {t("pay_preview_meta", { count: data.lines.length, blocking: data.blocking })}
            </div>
            {kind !== "thr" && data.reviews.length > 0 ? <ReviewIssues issues={data.reviews} /> : null}
            {kind === "thr" && thrReview.data && !thrReview.data.reviewed ? (
              <div className="grid" style={{ gap: 8 }}>
                <ReviewIssues issues={[thrReview.data]} />
                <button className="btn sm" type="button" onClick={() => setThrReviewOpen(true)}>
                  <ShieldCheck size={13} /> {t("review_record")}
                </button>
              </div>
            ) : null}
            {kind === "thr" ? (
              <div className="notice" style={{ alignItems: "flex-start" }}>
                <ShieldCheck size={15} />
                <div style={{ flex: 1 }}>
                  <div style={{ fontWeight: 600 }}>
                    {t("pay_thr_policy", {
                      state: data.thr_policy_confirmed
                        ? data.thr_policy === "prorate_by_absence" ? t("pay_thr_absence") : t("pay_thr_no_proration")
                        : t("pay_not_confirmed"),
                    })}
                  </div>
                  {data.thr_policy_confirmed ? (
                    <div className="small muted">{t("pay_thr_policy_recorded")}</div>
                  ) : (
                    <div className="row" style={{ gap: 8, marginTop: 8, flexWrap: "wrap" }}>
                      <select value={policy} onChange={(event) => setPolicy(event.target.value as typeof policy)}>
                        <option value="no_absence_proration">{t("pay_no_absence_proration")}</option>
                        <option value="prorate_by_absence">{t("pay_prorate_absence")}</option>
                      </select>
                      <input
                        type="password"
                        placeholder={t("pay_password_to_confirm")}
                        value={policyPassword}
                        onChange={(event) => setPolicyPassword(event.target.value)}
                      />
                      <button
                        className="btn sm"
                        type="button"
                        disabled={policyBusy || !policyPassword}
                        onClick={confirmPolicy}
                      >
                        {policyBusy ? t("pay_confirming") : t("pay_confirm_policy")}
                      </button>
                    </div>
                  )}
                </div>
              </div>
            ) : null}
            {kind === "thr" ? (
              <div className="notice" style={{ alignItems: "flex-start" }}>
                <ShieldCheck size={15} />
                <div style={{ flex: 1 }}>
                  <div style={{ fontWeight: 600 }}>
                    {t("pay_thr_pph", {
                      state: data.thr_pph21_confirmed
                        ? data.thr_pph21_withhold ? t("pay_withhold_ter") : t("pay_defer_annual")
                        : t("pay_not_confirmed"),
                    })}
                  </div>
                  {data.thr_pph21_confirmed ? (
                    <div className="small muted">{t("pay_pph_recorded")}</div>
                  ) : (
                    <div className="row" style={{ gap: 8, marginTop: 8, flexWrap: "wrap" }}>
                      <select value={pphWithhold ? "withhold" : "defer"} onChange={(event) => setPphWithhold(event.target.value === "withhold")}>
                        <option value="withhold">{t("pay_withhold_pph")}</option>
                        <option value="defer">{t("pay_defer_pph")}</option>
                      </select>
                      <input
                        type="password"
                        placeholder={t("pay_password_to_confirm")}
                        value={pphPassword}
                        onChange={(event) => setPphPassword(event.target.value)}
                      />
                      <button
                        className="btn sm"
                        type="button"
                        disabled={pphBusy || !pphPassword}
                        onClick={confirmPphPolicy}
                      >
                        {pphBusy ? t("pay_confirming") : t("pay_confirm_pph")}
                      </button>
                    </div>
                  )}
                </div>
              </div>
            ) : null}
            <div className="table" style={{ overflowX: "auto" }}>
              <table className="table">
                <thead>
                  <tr>
                    <th scope="col">{t("pay_employee")}</th>
                    <th scope="col" className="num">{t("pay_col_eligible")}</th>
                    <th scope="col" className="num">{t("pay_col_present")}</th>
                    <th scope="col" className="num">{t("pay_col_unpaid")}</th>
                    <th scope="col">{t("pay_col_deduct_half")}</th>
                    <th scope="col">{t("pay_col_overtime")}</th>
                    <th scope="col">{t("pay_col_bonus")}</th>
                    <th scope="col">{t("pay_col_additional")}</th>
                    <th scope="col">{t("pay_col_loan")}</th>
                    <th scope="col">{t("pay_col_other")}</th>
                    {kind === "final" ? <th scope="col">{t("pay_col_severance")}</th> : null}
                    {kind === "final" ? <th scope="col">{t("pay_col_unused_half")}</th> : null}
                    {kind === "final" ? <th scope="col">{t("pay_col_leave_per_day")}</th> : null}
                    <th scope="col">{t("pay_col_reason")}</th>
                  </tr>
                </thead>
                <tbody>
                  {data.lines.map((line) => {
                    const draft = drafts[line.input.employee_id] ?? draftFor(line, kind);
                    const rupiah = (value: number) => (value === 0 ? "" : value / 100);
                    const asSen = (value: string) => Math.max(0, Math.round(Number(value || 0) * 100));
                    return (
                      <tr key={line.input.employee_id}>
                        <td>
                          <div style={{ fontWeight: 550 }}>{line.input.employee_name}</div>
                          <div className="small muted">
                            {t("pay_row_workdays", { workdays: line.working_days, non: line.non_employed_workdays })}
                          </div>
                          <div className="small muted">
                            {t("pay_row_leave_loan", { days: line.unused_leave_x2 / 2, amount: formatIdr(line.loan_outstanding) })}
                          </div>
                          {kind === "final" ? (
                            <div className="small muted">{t("pay_row_severance", { amount: formatIdr(line.suggested_severance) })}</div>
                          ) : null}
                          {line.anomalies.length > 0 ? (
                            <div className="small" style={{ color: "var(--warning)", marginTop: 4 }}>
                              {line.anomalies.join(" · ")}
                            </div>
                          ) : null}
                        </td>
                        <td className="num">{t("pay_days_short", { count: line.eligible_workdays })}</td>
                        <td className="num">{t("pay_days_short", { count: line.present_days })}</td>
                        <td className="num">{t("pay_days_short", { count: line.unpaid_leave_x2 / 2 })}</td>
                        <td>
                          <input
                            type="number"
                            min={0}
                            max={line.missing_checkin_x2}
                            step={1}
                            value={draft.deduct}
                            aria-label={t("pay_aria_deduct", { name: line.input.employee_name })}
                            onChange={(event) => update(line.input.employee_id, "deduct", Number(event.target.value))}
                            style={{ width: 72 }}
                          />
                        </td>
                        <td>
                          <input
                            type="number"
                            min={0}
                            max={line.proposed_overtime_minutes}
                            step={15}
                            value={draft.overtime}
                            aria-label={t("pay_aria_overtime", { name: line.input.employee_name })}
                            onChange={(event) => update(line.input.employee_id, "overtime", Number(event.target.value))}
                            style={{ width: 88 }}
                          />
                        </td>
                        <td>
                          <input
                            type="number"
                            min={0}
                            value={rupiah(draft.bonus)}
                            aria-label={t("pay_aria_bonus", { name: line.input.employee_name })}
                            onChange={(event) => update(line.input.employee_id, "bonus", asSen(event.target.value))}
                            style={{ width: 96 }}
                          />
                        </td>
                        <td>
                          <input
                            type="number"
                            min={0}
                            value={rupiah(draft.additional)}
                            aria-label={t("pay_aria_additional", { name: line.input.employee_name })}
                            onChange={(event) => update(line.input.employee_id, "additional", asSen(event.target.value))}
                            style={{ width: 88 }}
                          />
                        </td>
                        <td>
                          <div className="grid" style={{ gap: 4 }}>
                            <select
                              value={draft.loanId ?? ""}
                              aria-label={t("pay_aria_loan", { name: line.input.employee_name })}
                              onChange={(event) => update(line.input.employee_id, "loanId", event.target.value || null)}
                              style={{ minWidth: 96 }}
                            >
                              <option value="">{t("pay_no_loan")}</option>
                              {line.active_loan_id ? <option value={line.active_loan_id}>{t("pay_active_loan")}</option> : null}
                            </select>
                            <input
                              type="number"
                              min={0}
                              value={rupiah(draft.loan)}
                              aria-label={t("pay_aria_loan_deduction", { name: line.input.employee_name })}
                              onChange={(event) => update(line.input.employee_id, "loan", asSen(event.target.value))}
                              style={{ width: 96 }}
                            />
                          </div>
                        </td>
                        <td>
                          <input
                            type="number"
                            min={0}
                            value={rupiah(draft.other)}
                            aria-label={t("pay_aria_other", { name: line.input.employee_name })}
                            onChange={(event) => update(line.input.employee_id, "other", asSen(event.target.value))}
                            style={{ width: 96 }}
                          />
                        </td>
                        {kind === "final" ? (
                          <td>
                            <input
                              type="number"
                              min={0}
                              value={rupiah(draft.severance)}
                              aria-label={t("pay_aria_severance", { name: line.input.employee_name })}
                              onChange={(event) => update(line.input.employee_id, "severance", asSen(event.target.value))}
                              style={{ width: 108 }}
                            />
                          </td>
                        ) : null}
                        {kind === "final" ? (
                          <td>
                            <input
                              type="number"
                              min={0}
                              max={line.unused_leave_x2}
                              step={1}
                              value={draft.unusedLeaveX2}
                              aria-label={t("pay_aria_unused", { name: line.input.employee_name })}
                              onChange={(event) => update(line.input.employee_id, "unusedLeaveX2", Number(event.target.value))}
                              style={{ width: 72 }}
                            />
                          </td>
                        ) : null}
                        {kind === "final" ? (
                          <td>
                            <input
                              type="number"
                              min={0}
                              value={rupiah(draft.leavePerDay)}
                              aria-label={t("pay_aria_leave_payout", { name: line.input.employee_name })}
                              onChange={(event) => update(line.input.employee_id, "leavePerDay", asSen(event.target.value))}
                              style={{ width: 108 }}
                            />
                          </td>
                        ) : null}
                        <td>
                          <input
                            value={draft.note}
                            aria-label={t("pay_aria_reason", { name: line.input.employee_name })}
                            placeholder={t("pay_reason_placeholder")}
                            onChange={(event) => update(line.input.employee_id, "note", event.target.value)}
                            style={{ minWidth: 150 }}
                          />
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            <div className="small faint">
              {t("pay_preview_footer")}
            </div>
          </>
        ) : null}
      </form>
    </Modal>
    {thrReviewOpen ? (
      <RecordReviewModal
        subject={{
          kind: "policy",
          id: "thr_pph21",
          scope: "thr_policy",
          label: t("review_thr_policy"),
          contentHash: thrReview.data?.content_hash,
        }}
        onClose={() => setThrReviewOpen(false)}
        onRecorded={() => void thrReview.refetch()}
      />
    ) : null}
    </>
  );
}

function AnnualTaxModal({ onClose }: { onClose: () => void }) {
  const t = useT();
  const queryClient = useQueryClient();
  const [year, setYear] = useState(Number(businessMonthStart().slice(0, 4)));
  const [reviewOpen, setReviewOpen] = useState(false);
  const [exportPath, setExportPath] = useState(`1721-a1-${year}.xlsx`);
  const [exportBusy, setExportBusy] = useState(false);
  const [exportError, setExportError] = useState<string | null>(null);
  const [exportResult, setExportResult] = useState<string | null>(null);
  const reviews = useQuery({
    queryKey: ["statutory-reviews"],
    queryFn: () => command<StatutoryReview[]>("statutory_reviews"),
  });
  const reconciliation = useQuery({
    queryKey: ["annual-tax", year],
    queryFn: () => command<AnnualTaxReconciliation>("annual_tax_reconciliation", { year }),
  });
  const data = reconciliation.data;
  const latestReview = (reviews.data ?? []).find((review) => review.subject_kind === "annual_report" && review.subject_id === String(year));

  useEffect(() => {
    setExportPath(`1721-a1-${year}.xlsx`);
    setExportResult(null);
    setExportError(null);
  }, [year]);

  async function exportAnnual(event: React.FormEvent) {
    event.preventDefault();
    setExportBusy(true);
    setExportError(null);
    setExportResult(null);
    try {
      const exported = await command<AnnualReportExport>("export_annual_reconciliation", { year, path: exportPath });
      setExportResult(t("review_annual_export_result", { path: exported.path, hash: exported.report_hash.slice(0, 16) }));
    } catch (caught) {
      setExportError(message(caught));
    } finally {
      setExportBusy(false);
    }
  }

  return (
    <>
    <Modal
      title={t("pay_annual_title")}
      subtitle={t("pay_annual_subtitle")}
      onClose={onClose}
      wide
    >
      <div className="grid" style={{ gap: 12 }}>
        <Field label={t("pay_tax_year")}>
          <input
            type="number"
            min={2000}
            max={2100}
            value={year}
            onChange={(event) => setYear(Number(event.target.value))}
            style={{ width: 140 }}
          />
        </Field>
        {reconciliation.isError ? <ErrorBox>{errorMessage(reconciliation.error)}</ErrorBox> : null}
        {data ? (
          <>
            <div className="grid kpis" style={{ gridTemplateColumns: "repeat(4, minmax(0, 1fr))" }}>
              <div className="card card-pad"><div className="small muted">{t("pay_gross")}</div><div>{formatIdr(data.gross)}</div></div>
              <div className="card card-pad"><div className="small muted">{t("pay_withheld")}</div><div>{formatIdr(data.withheld)}</div></div>
              <div className="card card-pad"><div className="small muted">{t("pay_annual_due")}</div><div>{formatIdr(data.tax_due)}</div></div>
              <div className="card card-pad"><div className="small muted">{t("pay_over_withheld")}</div><div>{formatIdr(data.over_withheld)}</div></div>
            </div>
            <div className="table" style={{ overflowX: "auto" }}>
              <table className="table">
                <thead>
                  <tr>
                    <th scope="col">{t("pay_employee")}</th>
                    <th scope="col" className="num">{t("pay_gross")}</th>
                    <th scope="col" className="num">{t("pay_col_jht_jp")}</th>
                    <th scope="col" className="num">{t("pay_col_occupational")}</th>
                    <th scope="col" className="num">{t("pay_col_ptkp")}</th>
                    <th scope="col" className="num">{t("pay_col_taxable")}</th>
                    <th scope="col" className="num">{t("pay_col_tax_due")}</th>
                    <th scope="col" className="num">{t("pay_col_withheld")}</th>
                    <th scope="col" className="num">{t("pay_col_delta")}</th>
                  </tr>
                </thead>
                <tbody>
                  {data.lines.map((line) => (
                    <tr key={line.employee_id}>
                      <td>{line.employee_name}</td>
                      <td className="num">{formatIdr(line.gross)}</td>
                      <td className="num">{formatIdr(line.employee_jht + line.employee_jp)}</td>
                      <td className="num">{formatIdr(line.occupational_allowance)}</td>
                      <td className="num">{formatIdr(line.ptkp)}</td>
                      <td className="num">{formatIdr(line.taxable)}</td>
                      <td className="num">{formatIdr(line.tax_due)}</td>
                      <td className="num">{formatIdr(line.withheld)}</td>
                      <td className="num">{formatIdr(line.over_withheld)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {data.lines.length === 0 ? <div className="empty">{t("pay_no_annual_runs", { year })}</div> : null}
            <div className="notice">
              <AlertTriangle size={15} />
              <div>
                {t("pay_annual_notice")}
              </div>
            </div>
            <div className="card card-pad grid" style={{ gap: 10 }}>
              <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
                <div>
                  <div style={{ fontWeight: 620 }}>{t("review_annual_report")}</div>
                  <div className="small muted">
                    {latestReview
                      ? t("review_latest", { name: latestReview.reviewer_name, date: latestReview.reviewed_on })
                      : t("review_pending")}
                  </div>
                </div>
                <button className="btn sm" type="button" onClick={() => setReviewOpen(true)}>
                  <ShieldCheck size={13} /> {t("review_record")}
                </button>
              </div>
              <form className="row" style={{ gap: 8, alignItems: "end", flexWrap: "wrap" }} onSubmit={exportAnnual}>
                <Field label={t("pay_destination")}>
                  <input value={exportPath} onChange={(event) => setExportPath(event.target.value)} style={{ minWidth: 260 }} />
                </Field>
                <button className="btn primary" type="submit" disabled={exportBusy || !exportPath || !data}>
                  {exportBusy ? t("common_saving") : t("review_annual_export")}
                </button>
              </form>
              {exportResult ? <div className="small" style={{ color: "var(--success)" }}>{exportResult}</div> : null}
              {exportError ? <ErrorBox>{exportError}</ErrorBox> : null}
            </div>
          </>
        ) : null}
      </div>
    </Modal>
    {reviewOpen ? (
      <RecordReviewModal
        subject={{ kind: "annual_report", id: String(year), scope: "annual_pph21", label: t("review_annual_report") }}
        onClose={() => setReviewOpen(false)}
        onRecorded={() => {
          void queryClient.invalidateQueries({ queryKey: ["statutory-reviews"] });
          void queryClient.invalidateQueries({ queryKey: ["annual-tax", year] });
        }}
      />
    ) : null}
    </>
  );
}

function message(caught: unknown): string {
  return errorMessage(caught);
}


function ExportDialog({ run, onClose }: { run: PayrollRun; onClose: () => void }) {
  const t = useT();
  const [path, setPath] = useState(`payroll-${run.period.slice(0, 7)}.xlsx`);
  const [busy, setBusy] = useState(false);
  const [operationId, setOperationId] = useState<string | null>(null);
  const [progress, setProgress] = useState<{ current: number; total: number } | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!isDesktop || !operationId) return;
    let stop: (() => void) | undefined;
    let cancelled = false;
    void listen<{ operation_id: string; current: number; total: number }>(
      "operation-progress",
      (event) => {
        if (event.payload.operation_id !== operationId) return;
        setProgress({ current: event.payload.current, total: event.payload.total });
      },
    ).then((unlisten) => {
      if (cancelled) unlisten();
      else stop = unlisten;
    });
    return () => {
      cancelled = true;
      stop?.();
    };
  }, [operationId]);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    setResult(null);
    setProgress(null);
    const id = crypto.randomUUID();
    setOperationId(id);
    try {
      const size = await command<number>("export_payroll", {
        run_id: run.id,
        path,
        operation_id: id,
      });
      setResult(t("settings_diagnostics_wrote", { size: (size / 1024).toFixed(1), path }));
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
      setOperationId(null);
    }
  }

  async function cancel() {
    if (!operationId) return;
    try {
      await command("cancel_operation", { operation_id: operationId });
    } catch (caught) {
      setError(message(caught));
    }
  }

  return (
    <Modal
      title={t("pay_export_title")}
      subtitle={t("pay_approve_subtitle", { kind: run.kind, period: run.period.slice(0, 7), count: run.totals.employees })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>{t("close")}</button>
          {busy ? (
            <button className="btn" type="button" onClick={cancel}>
              {t("pay_cancel_export")}
            </button>
          ) : null}
          <button className="btn primary" form="export-form" type="submit" disabled={busy || !path}>
            {busy ? t("pay_writing") : t("pay_write_xlsx")}
          </button>
        </>
      }
    >
      <form id="export-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <ShieldCheck size={15} />
          <div>
            {t("pay_export_notice")}
          </div>
        </div>
        <Field label={t("pay_destination")} hint={t("pay_destination_hint")}>
          <input value={path} onChange={(event) => setPath(event.target.value)} autoFocus />
        </Field>
        {progress ? (
          <div className="small muted">
            {t("pay_writing_line", { current: progress.current, total: progress.total })}
          </div>
        ) : null}
        {result ? (
          <div className="row small" style={{ gap: 6, color: "var(--success)" }}>
            <CheckCircle2 size={13} /> {result}
          </div>
        ) : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}
