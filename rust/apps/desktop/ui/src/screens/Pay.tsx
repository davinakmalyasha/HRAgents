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
  Employee,
  PayrollDecision,
  PayrollInput,
  PayrollPeriodInfo,
  PayrollPreview,
  PayrollReadiness,
  PayrollRun,
  PayrollView,
  PayslipView,
  RateTable,
  SessionView,
} from "../types";
import { ErrorBox, Field, Modal, StatusPill, errorMessage } from "../components/ui";
import { VirtualList, VirtualTable } from "../components/VirtualList";
import { RateTablesModal } from "../components/RateTables";

export function Pay({ session }: { session: SessionView }) {
  const queryClient = useQueryClient();
  const [selectedRun, setSelectedRun] = useState<string | null>(null);
  const [employeeId, setEmployeeId] = useState("");
  const [baseSalary, setBaseSalary] = useState("10000000");
  const [allowances, setAllowances] = useState("2000000");
  const [serviceMonths, setServiceMonths] = useState("30");
  const [period, setPeriod] = useState(businessMonthStart());
  const [kind, setKind] = useState<PayrollRun["kind"]>("monthly");
  const [approveOpen, setApproveOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [ratesOpen, setRatesOpen] = useState(false);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const employees = useQuery({ queryKey: ["employees"], queryFn: () => command<Employee[]>("list_employees") });
  const runs = useQuery({ queryKey: ["payroll-runs"], queryFn: () => command<PayrollRun[]>("payroll_runs") });
  const tables = useQuery({ queryKey: ["rate-tables"], queryFn: () => command<RateTable[]>("rate_tables") });
  const periodInfo = useQuery({
    queryKey: ["payroll-period-info", period],
    queryFn: () => command<PayrollPeriodInfo>("payroll_period_info", { period }),
  });

  const activeRun = useMemo(() => {
    const list = runs.data ?? [];
    return list.find((run) => run.id === selectedRun) ?? list[0] ?? null;
  }, [runs.data, selectedRun]);

  const required = new Set(["bpjs_kesehatan", "bpjs_ketenagakerjaan_jht", "bpjs_ketenagakerjaan_jp", "bpjs_jkk", "bpjs_jkm", "pph21_ter", "pph21_ptkp"]);
  const verifiedTables = (tables.data ?? []).filter((table) => table.verified && required.has(table.kind)).length;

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
          <h1>Pay</h1>
          <p>Prepare, reconcile, and sign off. This app never executes a payment.</p>
        </div>
        <div className="page-actions">
          <span className={`pill ${verifiedTables >= 7 ? "ok" : "warn"}`}>
            {verifiedTables >= 7 ? <CheckCircle2 size={11} /> : <AlertTriangle size={11} />}
            {verifiedTables >= 7 ? "rate tables verified" : `${verifiedTables}/7 tables verified`}
          </span>
        </div>
      </div>

      {error ? <ErrorBox>{error}</ErrorBox> : null}

      {verifiedTables < 7 ? (
        <div className="notice" style={{ marginBottom: 16 }}>
          <Database size={15} />
          <div style={{ flex: 1 }}>
            Statutory tables are operator-maintained. Payroll refuses to compute until they are entered,
            effective-dated, and verified. The demo fixture can seed the shape, but real installs must
            verify every figure against the current regulation.
          </div>
          <div className="row" style={{ gap: 6 }}>
            <button className="btn sm" onClick={() => setRatesOpen(true)}>
              Enter / verify rates
            </button>
            <button className="btn ghost sm" onClick={seedRates} disabled={busy}>
              Load demo shapes
            </button>
          </div>
        </div>
      ) : null}

      <div className="split">
        <div className="grid" style={{ alignContent: "start" }}>
          <section className="card">
            <div className="card-head">
              <h2>New run</h2>
              <span className="sub">monthly, THR, final, adjustment</span>
              <button className="btn sm" style={{ marginLeft: "auto" }} onClick={reviewCompany} disabled={busy}>
                Review &amp; run
              </button>
            </div>
            <form className="card-pad grid" style={{ gap: 12 }} onSubmit={compute}>
              <Field label="Employee">
                <select value={employeeId || employees.data?.[0]?.id || ""} onChange={(event) => setEmployeeId(event.target.value)}>
                  {(employees.data ?? []).map((employee) => (
                    <option key={employee.id} value={employee.id}>{employee.full_name}</option>
                  ))}
                </select>
              </Field>
              <div className="form-grid">
                <Field label="Base salary (IDR)">
                  <input type="number" value={baseSalary} onChange={(event) => setBaseSalary(event.target.value)} />
                </Field>
                <Field label="Fixed allowances (IDR)">
                  <input type="number" value={allowances} onChange={(event) => setAllowances(event.target.value)} />
                </Field>
                <Field label="Service months">
                  <input type="number" value={serviceMonths} onChange={(event) => setServiceMonths(event.target.value)} />
                </Field>
                <Field label="Kind">
                  <select value={kind} onChange={(event) => setKind(event.target.value as PayrollRun["kind"])}>
                    <option value="monthly">Monthly</option>
                    <option value="thr">THR / termination</option>
                    <option value="final">Final settlement</option>
                    <option value="adjustment">Adjustment</option>
                  </select>
                </Field>
                <Field label="Period" span>
                  <input type="date" value={period} onChange={(event) => setPeriod(event.target.value)} />
                </Field>
              </div>
              <button className="btn primary" type="submit" disabled={busy || verifiedTables < 7 || !periodInfo.data}>
                <Play size={15} /> {busy ? "Computing…" : "Compute manual run"}
              </button>
              <div className="small faint">
                Payroll is integer sen end to end. Rounding is half away from zero, once, and invariants
                reconcile gross, deductions, net, and employer cost.
              </div>
            </form>
          </section>

          <section className="card" style={{ overflow: "hidden" }}>
            <div className="card-head">
              <h2>Runs</h2>
              <span className="sub">{(runs.data ?? []).length}</span>
            </div>
            {(runs.data ?? []).length === 0 ? (
              <div className="empty"><div className="small">No payroll runs yet.</div></div>
            ) : (
              <VirtualList
                items={runs.data ?? []}
                getKey={(run) => run.id}
                ariaLabel="Payroll runs"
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
                      <span className="title" style={{ display: "block" }}>{run.kind} · {run.period.slice(0, 7)}</span>
                      <span className="meta" style={{ display: "block" }}>{run.totals.employees} employee(s) · net {formatIdr(run.totals.net)}</span>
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
              <div style={{ fontWeight: 600, color: "var(--ink)" }}>No run selected</div>
              <div className="small" style={{ marginTop: 4 }}>Compute a run to review lines, anomalies, and totals.</div>
            </div>
          )}
        </section>
      </div>

      {ratesOpen ? <RateTablesModal onClose={() => setRatesOpen(false)} /> : null}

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
  const blocking = run.anomalies.filter((anomaly) => anomaly.severity === "error").length;
  const [payslipFor, setPayslipFor] = useState<string | null>(null);
  const [resolveCode, setResolveCode] = useState<string | null>(null);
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
                {run.kind} · {run.period.slice(0, 7)}
              </h2>
              <StatusPill tone={run.status === "approved" ? "ok" : "info"} label={run.status} />
            </div>
            <div className="muted" style={{ marginTop: 3 }}>
              {run.totals.employees} employee(s) · {run.lines.length} line(s)
            </div>
          </div>
          <div style={{ marginLeft: "auto", textAlign: "right" }}>
            <div className="small faint">Net pay</div>
            <div style={{ fontSize: 23, fontWeight: 650, letterSpacing: "-0.03em" }}>{formatIdr(run.totals.net)}</div>
          </div>
        </div>
        <div className="grid three-col" style={{ marginTop: 16 }}>
          <MiniStat label="Gross" value={formatIdr(run.totals.gross)} />
          <MiniStat label="Employee deductions" value={formatIdr(run.totals.employee_deductions)} />
          <MiniStat label="Employer cost" value={formatIdr(run.totals.employer_cost)} />
        </div>
        <div className="row" style={{ marginTop: 15, gap: 8 }}>
          <button className="btn primary" onClick={onApprove} disabled={busy || run.status !== "computed" || blocking > 0}>
            <LockKeyhole size={14} /> Sign off payroll
          </button>
          <button className="btn" onClick={onExport} disabled={busy}>
            Export review packet
          </button>
          <span className="small faint" style={{ marginLeft: "auto" }}>
            {readiness.data
              ? readiness.data.ready
                ? "Ready to sign off"
                : `${readiness.data.blocking} must-fix item(s)`
              : blocking > 0 ? `${blocking} blocking anomaly(ies)` : "No blocking anomalies"}
          </span>
        </div>
      </div>

      {run.anomalies.length > 0 ? (
        <div className="card-pad" style={{ borderBottom: "1px solid var(--line)" }}>
          <div style={{ fontWeight: 600, marginBottom: 7 }}>Anomalies</div>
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
                  <button className="btn sm" onClick={() => setResolveCode(anomaly.code)}>
                    Resolve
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
        ariaLabel={`${run.kind} payroll lines`}
        gridTemplateColumns="2fr repeat(5, minmax(88px, 1fr)) 0.7fr"
        height={360}
        estimateSize={58}
        headers={[
          { label: "Employee" },
          { label: "Gross", className: "num" },
          { label: "BPJS", className: "num" },
          { label: "PPh 21", className: "num" },
          { label: "Deductions", className: "num" },
          { label: "Net", className: "num" },
          { label: "Payslip", className: "num" },
        ]}
        renderCells={(line) => [
          <div>
            <div style={{ fontWeight: 550 }}>{line.employee_name}</div>
            <div className="small muted">base {formatIdr(line.base_salary)}</div>
          </div>,
          formatIdr(line.gross),
          formatIdr(
            line.bpjs_kesehatan_employee + line.bpjs_jht_employee + line.bpjs_jp_employee,
          ),
          formatIdr(line.pph21),
          formatIdr(line.total_deductions),
          <span style={{ fontWeight: 650 }}>{formatIdr(line.net)}</span>,
          <button
            className="btn ghost sm"
            onClick={() => setPayslipFor(line.employee_id)}
            aria-label={`View payslip for ${line.employee_name}`}
          >
            View
          </button>,
        ]}
      />

      <div className="card-pad small muted" style={{ borderTop: "1px solid var(--line)" }}>
        <span className="row" style={{ gap: 6 }}>
          <ShieldCheck size={13} /> No payment execution. Export is a review packet for payroll/finance.
        </span>
      </div>

      {resolveCode ? (
        <ResolveAnomalyModal
          runId={run.id}
          code={resolveCode}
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
    </>
  );
}

function ResolveAnomalyModal({
  runId,
  code,
  onClose,
  onResolved,
}: {
  runId: string;
  code: string;
  onClose: () => void;
  onResolved: () => Promise<void>;
}) {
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
      await command("resolve_payroll_anomaly", { run_id: runId, code, note });
      await onResolved();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title="Resolve blocking anomaly"
      subtitle="This is a named exception, not a silent override. The reason is audited with the run."
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">Cancel</button>
          <button className="btn primary" form="resolve-anomaly" type="submit" disabled={busy || note.trim().length < 10 || !password}>
            {busy ? "Recording…" : "Record exception"}
          </button>
        </>
      }
    >
      <form id="resolve-anomaly" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <ShieldCheck size={15} />
          <div>
            <span className="mono">{code}</span> stays visible in the audit receipt.
            A human owns the treatment; the app does not recalculate the line.
          </div>
        </div>
        <Field label="Reason" hint="At least 10 characters. Who reviewed it, and why is this correct?">
          <textarea value={note} onChange={(event) => setNote(event.target.value)} autoFocus />
        </Field>
        <Field label="Confirm your password">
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
  const payslip = useQuery({
    queryKey: ["payslip", runId, employeeId],
    queryFn: () => command<PayslipView>("payslip", { run_id: runId, employee_id: employeeId }),
  });
  const data = payslip.data;
  return (
    <Modal
      title="Payslip"
      subtitle={data ? `${data.kind} · ${data.period.slice(0, 7)} · read-only` : "Loading payroll line…"}
      onClose={onClose}
      wide
    >
      {payslip.isLoading ? <div className="empty">Loading payslip…</div> : null}
      {payslip.isError ? <ErrorBox>{errorMessage(payslip.error)}</ErrorBox> : null}
      {data ? (
        <div className="grid" style={{ gap: 16 }}>
          <div className="row" style={{ alignItems: "flex-start", gap: 12 }}>
            <div>
              <div className="small faint">{data.company ?? "Company"}</div>
              <div style={{ fontSize: 19, fontWeight: 650, letterSpacing: "-0.02em" }}>
                {data.employee_name}
              </div>
              <div className="small muted">
                {[data.employee_no, data.job_title].filter(Boolean).join(" · ") || "Employee"}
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

          <PayslipSection title="Earnings" items={data.earnings} total={data.gross} totalLabel="Gross pay" />
          <PayslipSection
            title="Employee deductions"
            items={data.deductions}
            total={data.total_deductions}
            totalLabel="Total deductions"
          />

          <div className="row" style={{ borderTop: "1px solid var(--line)", paddingTop: 12, justifyContent: "space-between" }}>
            <div style={{ fontWeight: 650 }}>Take-home pay</div>
            <div style={{ fontWeight: 700, fontSize: 18 }}>{formatIdr(data.net)}</div>
          </div>

          <div>
            <div className="small faint" style={{ marginBottom: 6, textTransform: "uppercase", letterSpacing: "0.06em", fontSize: 10.5 }}>
              Employer contributions (not deducted)
            </div>
            {data.employer_contributions.length === 0 ? (
              <div className="small muted">No employer contributions on this line.</div>
            ) : (
              data.employer_contributions.map((item) => (
                <div className="row small" key={item.label} style={{ justifyContent: "space-between", padding: "3px 0" }}>
                  <span className="muted">{item.label}</span>
                  <span className="mono">{formatIdr(item.amount)}</span>
                </div>
              ))
            )}
            <div className="row small" style={{ justifyContent: "space-between", borderTop: "1px solid var(--line)", marginTop: 6, paddingTop: 6, fontWeight: 600 }}>
              <span>Employer cost</span>
              <span className="mono">{formatIdr(data.employer_cost)}</span>
            </div>
          </div>

          {data.notes.length > 0 ? (
            <div>
              <div className="small faint" style={{ marginBottom: 4 }}>Notes</div>
              {data.notes.map((note) => (
                <div className="small muted" key={note}>· {note}</div>
              ))}
            </div>
          ) : null}

          <div className="small faint">
            Reconciled from the stored payroll line. Read-only; this app never executes a payment.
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
  return (
    <div>
      <div className="small faint" style={{ marginBottom: 6, textTransform: "uppercase", letterSpacing: "0.06em", fontSize: 10.5 }}>
        {title}
      </div>
      {items.length === 0 ? (
        <div className="small muted">None on this line.</div>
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
      title="Sign off this payroll run"
      subtitle={`${run.kind} ${run.period.slice(0, 7)} · ${run.totals.employees} employee(s)`}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">Cancel</button>
          <button className="btn primary" form="approve-form" type="submit" disabled={busy || !password}>
            {busy ? "Signing…" : "Approve and freeze"}
            <ArrowRight size={15} />
          </button>
        </>
      }
    >
      <form id="approve-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <LockKeyhole size={15} />
          <div>
            Sign-off requires a fresh password. The run becomes immutable, the actor is{" "}
            <strong>{session.display_name}</strong>, and the audit receipt records the totals and payload
            hash. Corrections after this point supersede the run with a reason.
          </div>
        </div>
        <div className="detail-grid">
          <div className="fact"><div className="k">Gross</div><div className="v">{formatIdr(run.totals.gross)}</div></div>
          <div className="fact"><div className="k">Net</div><div className="v">{formatIdr(run.totals.net)}</div></div>
        </div>
        <Field label="Confirm your password">
          <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

type DecisionDraft = { deduct: number; overtime: number; note: string };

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
  const preview = useQuery({
    queryKey: ["payroll-preview", period],
    queryFn: () => command<PayrollPreview>("payroll_preview", { period }),
  });
  const data = preview.data;
  const [drafts, setDrafts] = useState<Record<string, DecisionDraft>>({});
  const [policy, setPolicy] = useState<"no_absence_proration" | "prorate_by_absence">("no_absence_proration");
  const [policyPassword, setPolicyPassword] = useState("");
  const [policyBusy, setPolicyBusy] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!data) return;
    setDrafts((current) => {
      const next = { ...current };
      for (const line of data.lines) {
        if (!next[line.input.employee_id]) {
          next[line.input.employee_id] = { deduct: 0, overtime: 0, note: "" };
        }
      }
      return next;
    });
    setPolicy(data.thr_policy);
  }, [data]);

  function update(employeeId: string, field: keyof DecisionDraft, value: number | string) {
    setDrafts((current) => ({
      ...current,
      [employeeId]: {
        ...(current[employeeId] ?? { deduct: 0, overtime: 0, note: "" }),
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

  async function compute(event: React.FormEvent) {
    event.preventDefault();
    if (!data) return;
    setBusy(true);
    setError(null);
    try {
      const decisions: PayrollDecision[] = data.lines.map((line) => {
        const draft = drafts[line.input.employee_id] ?? { deduct: 0, overtime: 0, note: "" };
        const deduct = Number(draft.deduct);
        const overtime = Number(draft.overtime);
        if (!Number.isInteger(deduct) || deduct < 0 || deduct > line.missing_checkin_x2) {
          throw new Error(`${line.input.employee_name}: deduct between 0 and ${line.missing_checkin_x2} half-day(s).`);
        }
        if (!Number.isInteger(overtime) || overtime < 0 || overtime > line.proposed_overtime_minutes) {
          throw new Error(`${line.input.employee_name}: overtime must be between 0 and ${line.proposed_overtime_minutes} minutes.`);
        }
        if ((deduct > 0 || overtime > 0) && draft.note.trim().length < 10) {
          throw new Error(`${line.input.employee_name}: enter a reason of at least 10 characters for a deduction or overtime.`);
        }
        return {
          employee_id: line.input.employee_id,
          deduct_missing_checkin_x2: deduct,
          approved_overtime_minutes: overtime,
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

  const thrNeedsPolicy = kind === "thr" && Boolean(data) && !data?.thr_policy_confirmed;

  return (
    <Modal
      title="Review payroll inputs"
      subtitle={`${period.slice(0, 7)} · hire/exit, holidays, and approved leave are server-derived; attendance is confirmed here`}
      onClose={onClose}
      wide
      footer={
        <>
          <button className="btn" type="button" onClick={onClose}>Cancel</button>
          <button
            className="btn primary"
            form="payroll-preview-form"
            type="submit"
            disabled={busy || !data || thrNeedsPolicy}
          >
            {busy ? "Computing…" : "Compute confirmed run"}
          </button>
        </>
      }
    >
      <form id="payroll-preview-form" onSubmit={compute} className="grid" style={{ gap: 12 }}>
        {preview.isLoading ? <div className="empty">Loading preview…</div> : null}
        {preview.isError ? <ErrorBox>{errorMessage(preview.error)}</ErrorBox> : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {data ? (
          <>
            <div className="small muted">
              {data.lines.length} employee(s) · {data.blocking} attendance advisor(ies). Zero means pay the
              preview as proposed; any deduction or approved overtime needs a reason.
            </div>
            {kind === "thr" ? (
              <div className="notice" style={{ alignItems: "flex-start" }}>
                <ShieldCheck size={15} />
                <div style={{ flex: 1 }}>
                  <div style={{ fontWeight: 600 }}>
                    THR policy: {data.thr_policy_confirmed
                      ? data.thr_policy === "prorate_by_absence" ? "absence prorates" : "no absence proration"
                      : "not confirmed"}
                  </div>
                  {data.thr_policy_confirmed ? (
                    <div className="small muted">This policy is recorded on the run.</div>
                  ) : (
                    <div className="row" style={{ gap: 8, marginTop: 8, flexWrap: "wrap" }}>
                      <select value={policy} onChange={(event) => setPolicy(event.target.value as typeof policy)}>
                        <option value="no_absence_proration">No absence proration</option>
                        <option value="prorate_by_absence">Prorate by absence</option>
                      </select>
                      <input
                        type="password"
                        placeholder="Password to confirm"
                        value={policyPassword}
                        onChange={(event) => setPolicyPassword(event.target.value)}
                      />
                      <button
                        className="btn sm"
                        type="button"
                        disabled={policyBusy || !policyPassword}
                        onClick={confirmPolicy}
                      >
                        {policyBusy ? "Confirming…" : "Confirm policy"}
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
                    <th scope="col">Employee</th>
                    <th scope="col" className="num">Eligible</th>
                    <th scope="col" className="num">Present</th>
                    <th scope="col" className="num">Unpaid</th>
                    <th scope="col" className="num">Missing ½d</th>
                    <th scope="col">Deduct ½d</th>
                    <th scope="col">Overtime min</th>
                    <th scope="col">Reason</th>
                  </tr>
                </thead>
                <tbody>
                  {data.lines.map((line) => {
                    const draft = drafts[line.input.employee_id] ?? { deduct: 0, overtime: 0, note: "" };
                    return (
                      <tr key={line.input.employee_id}>
                        <td>
                          <div style={{ fontWeight: 550 }}>{line.input.employee_name}</div>
                          <div className="small muted">
                            {line.working_days} workdays · {line.non_employed_workdays} non-employed
                          </div>
                          {line.anomalies.length > 0 ? (
                            <div className="small" style={{ color: "var(--warning)", marginTop: 4 }}>
                              {line.anomalies.join(" · ")}
                            </div>
                          ) : null}
                        </td>
                        <td className="num">{line.eligible_workdays}d</td>
                        <td className="num">{line.present_days}d</td>
                        <td className="num">{line.unpaid_leave_x2 / 2}d</td>
                        <td className="num">{line.missing_checkin_x2}</td>
                        <td>
                          <input
                            type="number"
                            min={0}
                            max={line.missing_checkin_x2}
                            step={1}
                            value={draft.deduct}
                            aria-label={`Deduct half-days for ${line.input.employee_name}`}
                            onChange={(event) => update(line.input.employee_id, "deduct", Number(event.target.value))}
                            style={{ width: 76 }}
                          />
                        </td>
                        <td>
                          <input
                            type="number"
                            min={0}
                            max={line.proposed_overtime_minutes}
                            step={15}
                            value={draft.overtime}
                            aria-label={`Approved overtime minutes for ${line.input.employee_name}`}
                            onChange={(event) => update(line.input.employee_id, "overtime", Number(event.target.value))}
                            style={{ width: 96 }}
                          />
                        </td>
                        <td>
                          <input
                            value={draft.note}
                            aria-label={`Reason for ${line.input.employee_name}`}
                            placeholder="10+ chars if adjusting"
                            onChange={(event) => update(line.input.employee_id, "note", event.target.value)}
                            style={{ minWidth: 160 }}
                          />
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            <div className="small faint">
              The server rebuilds this preview and rejects any salary, calendar, or leave value that is not in it.
            </div>
          </>
        ) : null}
      </form>
    </Modal>
  );
}

function message(caught: unknown): string {
  if (typeof caught === "object" && caught && "message" in caught) {
    return String((caught as { message: unknown }).message);
  }
  return String(caught);
}


function ExportDialog({ run, onClose }: { run: PayrollRun; onClose: () => void }) {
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
      setResult(`Wrote ${(size / 1024).toFixed(1)} KB to ${path}`);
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
      title="Export the payroll review packet"
      subtitle={`${run.kind} ${run.period.slice(0, 7)} · ${run.totals.employees} employee(s)`}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>Close</button>
          {busy ? (
            <button className="btn" type="button" onClick={cancel}>
              Cancel export
            </button>
          ) : null}
          <button className="btn primary" form="export-form" type="submit" disabled={busy || !path}>
            {busy ? "Writing…" : "Write XLSX"}
          </button>
        </>
      }
    >
      <form id="export-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <ShieldCheck size={15} />
          <div>
            This is a review packet for payroll/finance, not a bank instruction. The workbook contains
            a summary sheet and one line per employee. The export is written to the audit chain.
          </div>
        </div>
        <Field label="Destination path" hint="Absolute path on this machine. In browser preview the file is simulated.">
          <input value={path} onChange={(event) => setPath(event.target.value)} autoFocus />
        </Field>
        {progress ? (
          <div className="small muted">
            Writing line {progress.current} of {progress.total}…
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
