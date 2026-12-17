import { useDeferredValue, useEffect, useMemo, useState } from "react";
import { usePersistedState } from "../usePersistedState";
import { canMutate } from "../roles";
import { fetchAllPages } from "../paged";
import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowRight,
  CalendarDays,
  Check,
  ChevronRight,
  Download,
  FileText,
  Mail,
  Plus,
  UserPlus,
  Users,
} from "lucide-react";
import { businessToday, command, csvCell, downloadText, formatDate, formatDays, formatIdr, formatMonthYear } from "../api";
import type {
  AttendanceFinding,
  Compensation,
  Contract,
  DocumentHealth,
  Employee,
  EmployeeLoan,
  LeaveBalance,
  LeaveCalendar,
  LeaveRequest,
  LeaveType,
  SessionView,
  LeaveView,
  OnboardingPlan,
  Page,
  Shift,
} from "../types";
import { Avatar, ConfirmDialog, ErrorBox, Field, Modal, QueryState, ReasonDialog, StatusPill, errorMessage, useToast } from "../components/ui";
import { VirtualList } from "../components/VirtualList";
import { EmployeePicker } from "../components/EmployeePicker";
import { useT } from "../i18n";
import { useStatusLabel } from "../status";
import { GrowthTab, OffboardingTab } from "./PeopleGrowth";
import { DocumentRequests, DocumentVault } from "./Documents";

type Tab = "overview" | "onboarding" | "leave" | "growth" | "offboarding" | "documents";

export function People({ focusId, session }: { focusId?: string; session?: SessionView }) {
  const readOnly = !canMutate(session?.role);
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [selectedId, setSelectedId] = usePersistedState<string | null>("people:selected", null);
  const [createOpen, setCreateOpen] = useState(false);
  const [editOpen, setEditOpen] = useState(false);
  const [tab, setTab] = useState<Tab>("overview");
  const [error, setError] = useState<string | null>(null);
  const [dirQuery, setDirQuery] = usePersistedState("people:query", "");
  const [dirStatus, setDirStatus] = usePersistedState("people:status", "");
  const [fileBusy, setFileBusy] = useState(false);

  const employees = useQuery({ queryKey: ["employees"], queryFn: () => fetchAllPages<Employee>((limit, offset) => command<Page<Employee>>("list_employees_page", { limit, offset })) });
  // Directory text search runs server-side (FTS over name/no/title/org/
  // email) instead of filtering the whole fetched directory in the
  // renderer; the paged list above still backs selection/export. The
  // status filter then applies to the (already text-matched) result set.
  const deferredDirQuery = useDeferredValue(dirQuery);
  const trimmedDirQuery = deferredDirQuery.trim();
  const employeeSearch = useQuery({
    queryKey: ["employees-search", trimmedDirQuery],
    queryFn: () => command<Employee[]>("search_employees", { query: trimmedDirQuery, limit: 1_000 }),
    enabled: trimmedDirQuery.length > 0,
    placeholderData: keepPreviousData,
  });
  const filteredEmployees = useMemo(() => {
    const base = trimmedDirQuery ? (employeeSearch.data ?? []) : (employees.data ?? []);
    return base.filter((employee) => !dirStatus || employee.status === dirStatus);
  }, [employees.data, employeeSearch.data, trimmedDirQuery, dirStatus]);
  const active = useMemo(() => {
    const list = employees.data ?? [];
    return list.find((employee) => employee.id === selectedId) ?? list[0] ?? null;
  }, [employees.data, selectedId]);

  useEffect(() => {
    if (focusId && (employees.data ?? []).some((employee) => employee.id === focusId)) {
      setSelectedId(focusId);
      setTab("overview");
    }
  }, [focusId, employees.data]);

  // Deep links from Today may carry a leave-request id instead of an
  // employee id; resolve it to the employee and land on the Leave tab.
  const focusIsEmployee = Boolean(focusId && (employees.data ?? []).some((employee) => employee.id === focusId));
  const focusRequests = useQuery({
    queryKey: ["leave-requests-focus", focusId],
    queryFn: () => command<LeaveRequest[]>("list_leave_requests", { status: null }),
    enabled: Boolean(focusId && employees.data && !focusIsEmployee),
  });
  useEffect(() => {
    if (!focusId || focusIsEmployee) return;
    const hit = (focusRequests.data ?? []).find((request) => request.id === focusId);
    if (hit) {
      setSelectedId(hit.employee_id);
      setTab("leave");
    }
  }, [focusId, focusIsEmployee, focusRequests.data]);

  const onboarding = useQuery({
    queryKey: ["onboarding", active?.id],
    queryFn: () => command<OnboardingPlan | null>("onboarding_for", { employee_id: active?.id }),
    enabled: Boolean(active),
  });

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_people")}</h1>
          <p>{t("people_subtitle")}</p>
        </div>
        <div className="page-actions">
          <button
            type="button"
            className="btn"
            disabled={(employees.data ?? []).length === 0}
            title={(employees.data ?? []).length === 0 ? t("people_empty_title") : undefined}
            onClick={() => {
              const rows = (employees.data ?? []).map((employee) =>
                [
                  employee.employee_no,
                  employee.full_name,
                  employee.email ?? "",
                  employee.job_title ?? "",
                  employee.org_unit ?? "",
                  employee.status,
                  employee.hire_date ?? "",
                  employee.ptkp_status ?? "",
                  employee.dependents,
                ].map(csvCell).join(","),
              );
              downloadText(
                `employees-${businessToday()}.csv`,
                ["employee_no,full_name,email,job_title,org_unit,status,hire_date,ptkp_status,dependents", ...rows].join("\n"),
                "text/csv;charset=utf-8",
              );
              toast.ok(t("ui_action_done"));
            }}
          >
            <Download size={15} /> {t("people_export_csv")}
          </button>
          <button className="btn primary" onClick={() => setCreateOpen(true)} disabled={readOnly} title={readOnly ? t("role_readonly_note") : undefined}>
            <UserPlus size={15} /> {t("today_add_employee")}
          </button>
        </div>
      </div>

      {error ? <ErrorBox>{error}</ErrorBox> : null}
      {readOnly ? <div className="notice" role="note">{t("role_readonly_note")}</div> : null}

      <div className="split">
        <section className="card" style={{ overflow: "hidden" }}>
          <div className="card-head">
            <h2>{t("people_directory")}</h2>
            <span className="sub">{t("hire_showing_count", { shown: filteredEmployees.length, total: (employees.data ?? []).length })}</span>
          </div>
          <div className="grid" style={{ gap: 8, padding: "12px 14px", borderBottom: "1px solid var(--line)" }}>
            <input
              type="search"
              value={dirQuery}
              onChange={(event) => setDirQuery(event.target.value)}
              placeholder={t("people_search_placeholder")}
              aria-label={t("people_search_aria")}
              style={{ width: "100%" }}
            />
            <select value={dirStatus} onChange={(event) => setDirStatus(event.target.value)} aria-label={t("people_filter_status")} style={{ width: "100%" }}>
              <option value="">{t("people_filter_all_status")}</option>
              <option value="active">{t("status_active")}</option>
              <option value="probation">{t("status_probation")}</option>
              <option value="notice">{t("status_notice")}</option>
              <option value="exited">{t("status_exited")}</option>
            </select>
          </div>
          {trimmedDirQuery && employeeSearch.isError ? (
            <div className="card-pad" role="alert" aria-live="polite">
              <ErrorBox>{errorMessage(employeeSearch.error)}</ErrorBox>
              <button className="btn sm" type="button" style={{ marginTop: 8 }} onClick={() => void employeeSearch.refetch()}>
                {t("retry")}
              </button>
            </div>
          ) : null}
          <div aria-busy={employeeSearch.isFetching ? true : undefined}>
          <QueryState
            isLoading={employees.isLoading}
            isError={employees.isError}
            error={employees.error}
            onRetry={() => void employees.refetch()}
            empty={filteredEmployees.length === 0 && !employeeSearch.isError}
            emptyTitle={(employees.data ?? []).length === 0 ? t("people_empty_title") : t("hire_filter_nomatch")}
            emptyBody={(employees.data ?? []).length === 0 ? t("people_empty_body") : undefined}
          >
            <VirtualList
              items={filteredEmployees}
              getKey={(employee) => employee.id}
              ariaLabel={t("people_directory_aria")}
              height={520}
              estimateSize={58}
              renderRow={(employee) => (
                <button
                  className="list-row"
                  style={{
                    width: "100%",
                    border: 0,
                    borderBottom: "1px solid var(--line)",
                    background: active?.id === employee.id ? "var(--surface-muted)" : "transparent",
                    textAlign: "left",
                    cursor: "pointer",
                  }}
                  onClick={() => {
                    setSelectedId(employee.id);
                    setTab("overview");
                  }}
                >
                  <Avatar name={employee.full_name} />
                  <span className="grow">
                    <span className="title" style={{ display: "block" }}>{employee.full_name}</span>
                    <span className="meta" style={{ display: "block" }}>{employee.job_title}</span>
                  </span>
                  <ChevronRight size={15} className="faint" />
                </button>
              )}
            />
          </QueryState>
          </div>
        </section>

        <section className="card">
          {active ? (
            <>
              <div className="card-pad" style={{ borderBottom: "1px solid var(--line)" }}>
                <div className="row" style={{ alignItems: "flex-start" }}>
                  <Avatar name={active.full_name} size={44} />
                  <div>
                    <div className="row" style={{ gap: 8 }}>
                      <h2 style={{ margin: 0, fontSize: 21, letterSpacing: "-0.03em" }}>{active.full_name}</h2>
                      <StatusPill
                        tone={active.status === "active" ? "ok" : active.status === "notice" ? "warn" : "neutral"}
                        label={active.status}
                      />
                    </div>
                    <div className="muted" style={{ marginTop: 2 }}>
                      {active.job_title} · {active.org_unit} · {active.employee_no}
                    </div>
                    <div className="row small muted" style={{ gap: 14, marginTop: 7 }}>
                      {active.email ? <span className="row" style={{ gap: 5 }}><Mail size={12} />{active.email}</span> : null}
                      <span> {t("people_joined", { date: formatDate(active.hire_date) })}</span>
                    </div>
                  </div>
                  <div style={{ marginLeft: "auto", textAlign: "right" }}>
                    <button className="btn sm" style={{ marginBottom: 8 }} onClick={() => setEditOpen(true)} disabled={readOnly} title={readOnly ? t("role_readonly_note") : undefined}>
                      {t("people_edit_record")}
                    </button>
                    <button
                      type="button"
                      className="btn sm ghost"
                      style={{ marginBottom: 8, marginLeft: 6 }}
                      disabled={fileBusy}
                      aria-busy={fileBusy}
                      onClick={async () => {
                        if (fileBusy) return;
                        setFileBusy(true);
                        try {
                          const file = await command<unknown>("employee_file", { employee_id: active.id });
                          downloadText(
                            `employee-${active.employee_no}-${businessToday()}.json`,
                            JSON.stringify(file, null, 2),
                            "application/json;charset=utf-8",
                          );
                          toast.ok(t("ui_action_done"));
                        } catch (caught) {
                          setError(errorMessage(caught));
                        } finally {
                          setFileBusy(false);
                        }
                      }}
                    >
                      <Download size={13} /> {fileBusy ? t("common_loading") : t("people_export_file")}
                    </button>
                    <div className="faint small">{t("people_payroll_profile")}</div>
                    <div style={{ fontWeight: 600 }}>
                      {active.jkk_risk_class ? t("people_jkk_class", { class: active.jkk_risk_class }) : t("people_jkk_not_set")}
                    </div>
                    <div className="small muted">{active.ptkp_status ?? t("people_ptkp_not_set")} · {t("people_dependents", { count: active.dependents })}</div>
                  </div>
                </div>
              </div>

              <div
                className="tabs"
                role="tablist"
                aria-label={t("people_tab_overview")}
                onKeyDown={(event) => {
                  const order = ["overview", "onboarding", "leave", "growth", "offboarding", "documents"] as const;
                  const current = order.indexOf(tab as (typeof order)[number]);
                  if (current < 0) return;
                  let next: number | null = null;
                  if (event.key === "ArrowRight") next = (current + 1) % order.length;
                  if (event.key === "ArrowLeft") next = (current - 1 + order.length) % order.length;
                  if (event.key === "Home") next = 0;
                  if (event.key === "End") next = order.length - 1;
                  if (next === null) return;
                  event.preventDefault();
                  setTab(order[next]);
                  document.getElementById(`people-tab-${order[next]}`)?.focus();
                }}
              >
                {(
                  [
                    ["overview", t("people_tab_overview")],
                    ["onboarding", `${t("today_onboarding")} ${onboarding.data ? `(${onboarding.data.steps.filter((step) => step.status === "done").length}/${onboarding.data.steps.length})` : ""}`],
                    ["leave", t("reports_leave")],
                    ["growth", t("people_tab_growth")],
                    ["offboarding", t("people_tab_offboarding")],
                    ["documents", t("nav_documents")],
                  ] as const
                ).map(([key, label]) => (
                  <button
                    key={key}
                    id={`people-tab-${key}`}
                    role="tab"
                    aria-selected={tab === key}
                    aria-controls={`people-panel-${key}`}
                    tabIndex={tab === key ? 0 : -1}
                    className={`tab ${tab === key ? "active" : ""}`}
                    onClick={() => setTab(key)}
                  >
                    {label}
                  </button>
                ))}
              </div>

              <div className="card-pad" role="tabpanel" id={`people-panel-${tab}`} aria-labelledby={`people-tab-${tab}`}>
                {tab === "overview" ? <Overview key={active.id} employee={active} readOnly={readOnly} /> : null}
                {tab === "onboarding" && onboarding.isLoading ? (
                  <div className="empty" aria-busy="true">
                    <div className="small">{t("common_loading")}</div>
                  </div>
                ) : null}
                {tab === "onboarding" && onboarding.isError ? (
                  <div className="grid" style={{ gap: 10 }}>
                    <ErrorBox>{errorMessage(onboarding.error)}</ErrorBox>
                    <div>
                      <button className="btn sm" type="button" onClick={() => void onboarding.refetch()}>
                        {t("retry")}
                      </button>
                    </div>
                  </div>
                ) : null}
                {tab === "onboarding" && !onboarding.isLoading && !onboarding.isError ? (
                  <OnboardingTab
                    key={active.id}
                    employee={active}
                    plan={onboarding.data ?? null}
                    onChange={async () => {
                      await queryClient.invalidateQueries({ queryKey: ["onboarding", active.id] });
                      await queryClient.invalidateQueries({ queryKey: ["today"] });
                    }}
                    onError={setError}
                    readOnly={readOnly}
                  />
                ) : null}
                {tab === "leave" ? (
                  <LeaveTab key={active.id} employee={active} employees={employees.data ?? []} onError={setError} readOnly={readOnly} />
                ) : null}
                {tab === "growth" ? <GrowthTab key={active.id} employee={active} onError={setError} readOnly={readOnly} /> : null}
                {tab === "offboarding" ? <OffboardingTab key={active.id} employee={active} onError={setError} readOnly={readOnly} /> : null}
                {tab === "documents" ? (
                  <div className="grid" style={{ gap: 18 }} key={active.id}>
                    <DocumentVault ownerType="employee" ownerId={active.id} ownerLabel={active.full_name} onError={setError} readOnly={readOnly} />
                    <DocumentRequests employeeId={active.id} employeeName={active.full_name} onError={setError} />
                  </div>
                ) : null}
              </div>
            </>
          ) : (
            <div className="empty" style={{ padding: "70px 24px" }}>
              <div className="icon"><Users size={18} /></div>
              <div style={{ fontWeight: 600, color: "var(--ink)" }}>{t("people_no_selected")}</div>
              <div className="small" style={{ marginTop: 4 }}>{t("people_no_selected_body")}</div>
            </div>
          )}
        </section>
      </div>

      {editOpen && active ? (
        <EditEmployeeDialog
          employee={active}
          onClose={() => setEditOpen(false)}
          onSaved={async () => {
            setEditOpen(false);
            await queryClient.invalidateQueries({ queryKey: ["employees"] });
            await queryClient.invalidateQueries({ queryKey: ["document-health"] });
            await queryClient.invalidateQueries({ queryKey: ["today"] });
          }}
        />
      ) : null}

      {createOpen ? (
        <CreateEmployeeDialog
          onWarning={(warning) => toast.error(warning)}
          onClose={() => setCreateOpen(false)}
          onCreated={async (employee) => {
            setCreateOpen(false);
            setSelectedId(employee.id);
            setTab("overview");
            await queryClient.invalidateQueries({ queryKey: ["employees"] });
            await queryClient.invalidateQueries({ queryKey: ["today"] });
          }}
        />
      ) : null}
    </>
  );
}

function Overview({ employee, readOnly = false }: { employee: Employee; readOnly?: boolean }) {
  const statusLabel = useStatusLabel();
  const t = useT();
  const queryClient = useQueryClient();
  const month = businessToday().slice(0, 7);
  const [kind, setKind] = useState<Contract["kind"]>("permanent");
  const [start, setStart] = useState(employee.hire_date);
  const [end, setEnd] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const contracts = useQuery({
    queryKey: ["contracts", employee.id],
    queryFn: () => command<Contract[]>("list_contracts", { employee_id: employee.id }),
  });
  const compensation = useQuery({
    queryKey: ["compensation", employee.id],
    queryFn: () => command<Compensation[]>("list_compensations", { employee_id: employee.id }),
  });
  const currentComp = useQuery({
    queryKey: ["compensation-current", employee.id],
    queryFn: () => command<Compensation | null>("compensation_for", { employee_id: employee.id, on: businessToday() }),
  });
  const [base, setBase] = useState("");
  const [fixed, setFixed] = useState("0");
  const [variable, setVariable] = useState("0");
  const [effective, setEffective] = useState(businessToday());
  // The amount in force today — never a future-dated row shown as current.
  const latestComp = currentComp.data ?? null;
  const nextComp = (compensation.data ?? [])
    .filter((item) => item.effective_from > businessToday())
    .sort((a, b) => a.effective_from.localeCompare(b.effective_from))[0] ?? null;
  const findings = useQuery({
    queryKey: ["attendance-findings", employee.id, month],
    queryFn: () => command<AttendanceFinding[]>("attendance_findings", {
      employee_id: employee.id,
      year: Number(month.slice(0, 4)),
      month: Number(month.slice(5, 7)),
    }),
  });
  const health = useQuery({
    queryKey: ["document-health"],
    queryFn: () => command<DocumentHealth>("document_health"),
  });
  const loans = useQuery({
    queryKey: ["loans", employee.id],
    queryFn: () => command<EmployeeLoan[]>("loans", { employee_id: employee.id }),
  });
  const [loanPrincipal, setLoanPrincipal] = useState("");
  const [loanInstallment, setLoanInstallment] = useState("");
  const [loanStart, setLoanStart] = useState(businessToday());
  const [loanNote, setLoanNote] = useState("");
  const [closeLoanFor, setCloseLoanFor] = useState<EmployeeLoan | null>(null);
  const [terminateFor, setTerminateFor] = useState<Contract | null>(null);

  async function createLoan(event: React.FormEvent) {
    if (readOnly || busy) return;
    event.preventDefault();
    const principal = Number(loanPrincipal);
    const installment = Number(loanInstallment);
    if (!Number.isFinite(principal) || !Number.isFinite(installment) || principal <= 0 || installment <= 0) {
      setError(t("pay_row_negative"));
      return;
    }
    if (installment > principal) {
      setError(`${t("people_monthly_rp")} > ${t("people_principal_rp")}`);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const rupiah = (value: string) => Math.round(Number(value || 0) * 100);
      await command<EmployeeLoan>("create_loan", {
        employee_id: employee.id,
        principal_sen: rupiah(loanPrincipal),
        monthly_installment_sen: rupiah(loanInstallment),
        start_date: loanStart,
        note: loanNote.trim() || null,
      });
      setLoanPrincipal("");
      setLoanInstallment("");
      setLoanNote("");
      await queryClient.invalidateQueries({ queryKey: ["loans", employee.id] });
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function closeLoan(loan: EmployeeLoan, reason: string, password: string) {
    if (readOnly) return;
    await command("reauth", { password });
    await command("close_loan", { loan_id: loan.id, reason });
    await queryClient.invalidateQueries({ queryKey: ["loans", employee.id] });
  }
  async function saveCompensation(event: React.FormEvent) {
    if (readOnly || busy) return;
    event.preventDefault();
    const amounts = [Number(base), Number(fixed || 0), Number(variable || 0)];
    if (base.trim() === "" || amounts.some((value) => !Number.isFinite(value) || value < 0)) {
      setError(t("offer_salary_invalid"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const rupiah = (value: string) => Math.round(Number(value || 0) * 100);
      await command<Compensation>("set_compensation", {
        input: {
          employee_id: employee.id,
          effective_from: effective,
          base_salary: rupiah(base),
          fixed_allowances: rupiah(fixed),
          variable_allowances: rupiah(variable),
        },
      });
      setBase("");
      await queryClient.invalidateQueries({ queryKey: ["compensation", employee.id] });
      await queryClient.invalidateQueries({ queryKey: ["compensation-current", employee.id] });
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function createContract(event: React.FormEvent) {
    if (readOnly || busy) return;
    event.preventDefault();
    if (!start || (end && end < start)) {
      setError(t("offer_dates_invalid"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await command<Contract>("create_contract", {
        input: {
          employee_id: employee.id,
          kind,
          start_date: start,
          end_date: end || null,
        },
      });
      setEnd("");
      await queryClient.invalidateQueries({ queryKey: ["contracts", employee.id] });
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function terminateContract(contract: Contract) {
    if (readOnly || busy) return;
    setBusy(true);
    setError(null);
    try {
      await command("terminate_contract", { contract_id: contract.id, on: businessToday() });
      await queryClient.invalidateQueries({ queryKey: ["contracts", employee.id] });
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="grid" style={{ gap: 18 }}>
      <div className="detail-grid">
        <Fact k={t("common_employee_number")} v={employee.employee_no} />
        <Fact k={t("people_fact_employment")} v={statusLabel(employee.status)} />
        <Fact k={t("people_fact_hire_date")} v={formatDate(employee.hire_date)} />
        <Fact k={t("common_department")} v={employee.org_unit} />
        <Fact k={t("people_fact_ptkp")} v={employee.ptkp_status ?? t("common_not_set")} />
        <Fact k={t("people_fact_dependents")} v={String(employee.dependents)} />
        <Fact k={t("people_fact_jkk")} v={employee.jkk_risk_class ? t("people_class", { value: employee.jkk_risk_class }) : t("common_not_set")} />
        <Fact k={t("people_fact_bank")} v={employee.bank_name ? `${employee.bank_name} · ${employee.bank_account ?? ""}` : t("common_not_set")} />
        <Fact k="BPJS Kesehatan" v={employee.bpjs_kesehatan_no ?? t("common_not_set")} />
        <Fact k="BPJS Ketenagakerjaan" v={employee.bpjs_ketenagakerjaan_no ?? t("common_not_set")} />
      </div>
      <section className="card card-pad">
        <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("people_compensation")}</div>
        {currentComp.isLoading ? (
          <div className="small muted" aria-busy="true">{t("common_loading")}</div>
        ) : currentComp.isError ? (
          <ErrorBox>
            {errorMessage(currentComp.error)}{" "}
            <button className="btn sm" type="button" onClick={() => void currentComp.refetch()}>
              {t("retry")}
            </button>
          </ErrorBox>
        ) : latestComp ? (
          <div className="detail-grid">
            <Fact k={t("common_effective_from")} v={formatDate(latestComp.effective_from)} />
            <Fact k={t("people_base_salary")} v={formatIdr(latestComp.base_salary)} />
            <Fact k={t("people_fixed_allowances")} v={formatIdr(latestComp.fixed_allowances)} />
            <Fact k={t("people_variable_allowances")} v={formatIdr(latestComp.variable_allowances)} />
          </div>
        ) : (
          <div className="small muted">{t("people_no_compensation")}</div>
        )}
        {compensation.isError ? (
          <div style={{ marginTop: 6 }}>
            <ErrorBox>
              {errorMessage(compensation.error)}{" "}
              <button className="btn sm" type="button" onClick={() => void compensation.refetch()}>
                {t("retry")}
              </button>
            </ErrorBox>
          </div>
        ) : nextComp ? (
          <div className="small muted" style={{ marginTop: 6 }}>
            {t("people_comp_next", { amount: formatIdr(nextComp.base_salary), date: formatDate(nextComp.effective_from) })}
          </div>
        ) : null}
        <form className="row" style={{ gap: 8, marginTop: 10, flexWrap: "wrap", alignItems: "flex-end" }} onSubmit={saveCompensation}>
          <label className="small">{t("people_base_rp")}<input type="number" min="0" value={base} disabled={readOnly} onChange={(event) => setBase(event.target.value)} placeholder="10000000" style={{ width: 130 }} required /></label>
          <label className="small">{t("people_fixed_rp")}<input type="number" min="0" value={fixed} disabled={readOnly} onChange={(event) => setFixed(event.target.value)} style={{ width: 110 }} /></label>
          <label className="small">{t("people_variable_rp")}<input type="number" min="0" value={variable} disabled={readOnly} onChange={(event) => setVariable(event.target.value)} style={{ width: 110 }} /></label>
          <label className="small">{t("common_effective")}<input type="date" value={effective} disabled={readOnly} onChange={(event) => setEffective(event.target.value)} required /></label>
          <button
            className="btn sm"
            type="submit"
            disabled={busy || readOnly || base.trim() === "" || [base, fixed, variable].some((value) => !Number.isFinite(Number(value || 0)) || Number(value || 0) < 0)}
            title={readOnly ? t("role_readonly_note") : base.trim() === "" || [base, fixed, variable].some((value) => !Number.isFinite(Number(value || 0)) || Number(value || 0) < 0) ? t("offer_salary_invalid") : undefined}
          >
            {t("people_save_compensation")}
          </button>
        </form>
      </section>

      <section className="card card-pad">
        <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("people_contracts")}</div>
        {contracts.isLoading ? (
          <div className="small muted" aria-busy="true">{t("common_loading")}</div>
        ) : contracts.isError ? (
          <ErrorBox>
            {errorMessage(contracts.error)}{" "}
            <button className="btn sm" type="button" onClick={() => void contracts.refetch()}>
              {t("retry")}
            </button>
          </ErrorBox>
        ) : (contracts.data ?? []).length === 0 ? (
          <div className="small muted">{t("people_no_contract")}</div>
        ) : (
          <div className="grid" style={{ gap: 6 }}>
            {(contracts.data ?? []).map((contract) => (
              <div className="row" key={contract.id} style={{ gap: 8, flexWrap: "wrap" }}>
                <span className="pill">{contract.kind.replaceAll("_", " ")}</span>
                <span className="small">{formatDate(contract.start_date)} → {contract.end_date ? formatDate(contract.end_date) : t("people_open_ended")}</span>
                <StatusPill tone={contract.status === "active" ? "ok" : contract.status === "terminated" ? "bad" : "neutral"} label={contract.status} />
                {contract.status === "active" ? (
                  <button className="btn ghost sm" disabled={busy || readOnly} onClick={() => setTerminateFor(contract)}>{t("people_terminate")}</button>
                ) : null}
              </div>
            ))}
          </div>
        )}
        <form className="row" style={{ gap: 8, marginTop: 10, flexWrap: "wrap", alignItems: "flex-end" }} onSubmit={createContract}>
          <label className="small">{t("people_contract_kind")}
            <select value={kind} disabled={readOnly} onChange={(event) => setKind(event.target.value as Contract["kind"])}>
              <option value="permanent">{t("people_contract_permanent")}</option>
              <option value="fixed_term">{t("people_contract_fixed_term")}</option>
              <option value="probation">{t("people_contract_probation")}</option>
              <option value="intern">{t("people_contract_intern")}</option>
            </select>
          </label>
          <label className="small">{t("common_start")}<input type="date" value={start} disabled={readOnly} onChange={(event) => setStart(event.target.value)} required /></label>
          <label className="small">{t("common_end")}<input type="date" value={end} disabled={readOnly} min={start || undefined} onChange={(event) => setEnd(event.target.value)} /></label>
          <button
            className="btn sm"
            type="submit"
            disabled={busy || readOnly || !start || (!!end && !!start && end < start)}
            title={readOnly ? t("role_readonly_note") : end && start && end < start ? t("offer_dates_invalid") : undefined}
          >
            {t("people_add_contract")}
          </button>
        </form>
        {error ? <div className="small" style={{ color: "var(--danger)", marginTop: 6 }}>{error}</div> : null}
      </section>

      {findings.isError ? (
        <section className="card card-pad">
          <ErrorBox>
            {errorMessage(findings.error)}{" "}
            <button className="btn sm" type="button" onClick={() => void findings.refetch()}>
              {t("retry")}
            </button>
          </ErrorBox>
        </section>
      ) : null}
      {(findings.data ?? []).length > 0 ? (
        <section className="card card-pad">
          <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("people_attendance_month")}</div>
          <ul className="small muted" style={{ margin: 0, paddingLeft: 18, lineHeight: 1.7 }}>
            {findings.data!.map((finding, index) => (
              <li key={index}>{finding.detail}</li>
            ))}
          </ul>
        </section>
      ) : null}
      {health.isError ? (
        <section className="card card-pad">
          <ErrorBox>
            {errorMessage(health.error)}{" "}
            <button className="btn sm" type="button" onClick={() => void health.refetch()}>
              {t("retry")}
            </button>
          </ErrorBox>
        </section>
      ) : null}
      {(health.data && (health.data.expiring.length > 0 || health.data.overdue_requests.length > 0)) ? (
        <section className="card card-pad">
          <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("people_documents_attention")}</div>
          <ul className="small muted" style={{ margin: 0, paddingLeft: 18, lineHeight: 1.7 }}>
            {health.data.expiring.slice(0, 5).map((item) => (
              <li key={item}>{item}</li>
            ))}
            {health.data.overdue_requests.slice(0, 5).map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </section>
      ) : null}
      <section className="card card-pad">
        <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("people_loans")}</div>
        {loans.isLoading ? (
          <div className="small muted" aria-busy="true">{t("common_loading")}</div>
        ) : loans.isError ? (
          <ErrorBox>
            {errorMessage(loans.error)}{" "}
            <button className="btn sm" type="button" onClick={() => void loans.refetch()}>
              {t("retry")}
            </button>
          </ErrorBox>
        ) : (loans.data ?? []).length === 0 ? (
          <div className="small muted">{t("people_no_loan")}</div>
        ) : (
          <div className="grid" style={{ gap: 6 }}>
            {(loans.data ?? []).map((loan) => (
              <div className="row" key={loan.id} style={{ gap: 8, flexWrap: "wrap" }}>
                <StatusPill tone={loan.status === "active" ? "warn" : "neutral"} label={loan.status} />
                <span className="small">{t("people_loan_outstanding", { outstanding: formatIdr(loan.outstanding), principal: formatIdr(loan.principal) })}</span>
                <span className="small muted">{t("people_loan_installment", { amount: formatIdr(loan.monthly_installment), date: formatDate(loan.start_date) })}</span>
                {loan.status === "active" ? (
                  <button className="btn ghost sm" disabled={busy || readOnly} onClick={() => setCloseLoanFor(loan)}>{t("people_close_loan")}</button>
                ) : null}
              </div>
            ))}
          </div>
        )}
        <form className="row" style={{ gap: 8, marginTop: 10, flexWrap: "wrap", alignItems: "flex-end" }} onSubmit={createLoan}>
          <label className="small">{t("people_principal_rp")}<input type="number" min="1" value={loanPrincipal} disabled={readOnly} onChange={(event) => setLoanPrincipal(event.target.value)} style={{ width: 120 }} required /></label>
          <label className="small">{t("people_monthly_rp")}<input type="number" min="1" max={loanPrincipal || undefined} value={loanInstallment} disabled={readOnly} onChange={(event) => setLoanInstallment(event.target.value)} style={{ width: 110 }} required /></label>
          <label className="small">{t("common_start")}<input type="date" value={loanStart} disabled={readOnly} onChange={(event) => setLoanStart(event.target.value)} required /></label>
          <label className="small">{t("common_note")}<input value={loanNote} disabled={readOnly} onChange={(event) => setLoanNote(event.target.value)} style={{ width: 160 }} /></label>
          <button
            className="btn sm"
            type="submit"
            disabled={
              busy || readOnly ||
              !Number.isFinite(Number(loanPrincipal)) || Number(loanPrincipal) <= 0 ||
              !Number.isFinite(Number(loanInstallment)) || Number(loanInstallment) <= 0 ||
              Number(loanInstallment) > Number(loanPrincipal)
            }
            title={readOnly ? t("role_readonly_note") : Number(loanInstallment) > Number(loanPrincipal) && loanPrincipal ? `${t("people_monthly_rp")} > ${t("people_principal_rp")}` : t("pay_row_negative")}
          >
            {t("people_add_loan")}
          </button>
        </form>
      </section>

      <div className="notice">
        <FileText size={15} />
        <div>
          {t("people_overview_notice")}
        </div>
      </div>

      {closeLoanFor ? (
        <ReasonDialog
          title={t("people_close_loan_title")}
          body={t("people_close_loan_body", { name: employee.full_name, outstanding: formatIdr(closeLoanFor.outstanding) })}
          confirmLabel={t("people_close_loan")}
          danger
          requirePassword
          onClose={() => setCloseLoanFor(null)}
          onSubmit={async (reason, password) => {
            await closeLoan(closeLoanFor, reason, password);
          }}
        />
      ) : null}
      {terminateFor ? (
        <ConfirmDialog
          title={t("people_terminate_title")}
          body={t("people_terminate_confirm", { date: formatDate(businessToday()) })}
          confirmLabel={t("people_terminate")}
          danger
          busy={busy}
          onClose={() => setTerminateFor(null)}
          onConfirm={() => {
            const contract = terminateFor;
            setTerminateFor(null);
            void terminateContract(contract);
          }}
        />
      ) : null}
    </div>
  );
}

function OnboardingTab({
  employee,
  plan,
  onChange,
  onError,
  readOnly = false,
}: {
  employee: Employee;
  plan: OnboardingPlan | null;
  onChange: () => Promise<void>;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [skipFor, setSkipFor] = useState<{ key: string; title: string } | null>(null);

  async function start() {
    if (readOnly || busy) return;
    setBusy(true);
    onError(null);
    try {
      await command("start_onboarding", { employee_id: employee.id, template: null });
      await onChange();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function complete(stepKey: string) {
    if (readOnly || busy) return;
    setBusy(true);
    onError(null);
    try {
      await command("complete_onboarding_step", { employee_id: employee.id, step_key: stepKey });
      await onChange();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function skip(stepKey: string, reason: string) {
    if (readOnly || busy) return;
    setBusy(true);
    onError(null);
    try {
      await command("skip_onboarding_step", { employee_id: employee.id, step_key: stepKey, reason });
      await onChange();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  if (!plan) {
    return (
      <div className="empty" style={{ padding: "34px 12px" }}>
        <div className="icon"><Check size={18} /></div>
        <div style={{ fontWeight: 600, color: "var(--ink)" }}>{t("people_no_onboarding")}</div>
        <div className="small" style={{ marginTop: 4, marginBottom: 12 }}>
          {t("people_start_onboarding_body", { name: employee.full_name })}
        </div>
        <button className="btn primary" onClick={start} disabled={busy || readOnly}>
          <Plus size={15} /> {t("people_start_onboarding")}
        </button>
      </div>
    );
  }

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div>
          <div style={{ fontWeight: 620 }}>{plan.template_name}</div>
          <div className="small muted">
            {t("people_steps_complete", {
              done: plan.steps.filter((step) => step.status === "done").length,
              total: plan.steps.length,
            })}
          </div>
        </div>
        <StatusPill tone={plan.status === "completed" ? "ok" : "info"} label={plan.status.replaceAll("_", " ")} />
      </div>
      <div
        className="bar"
        style={{ marginBottom: 12 }}
        role="progressbar"
        aria-label={t("today_onboarding_progress")}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={plan.steps.length > 0 ? Math.round((plan.steps.filter((step) => step.status === "done").length / plan.steps.length) * 100) : 0}
      >
        <span style={{ width: `${plan.steps.length > 0 ? (plan.steps.filter((step) => step.status === "done").length / plan.steps.length) * 100 : 0}%` }} />
      </div>
      {plan.steps.map((step) => (
        <div className="check-step" key={step.key}>
          <button
            type="button"
            className={`check ${step.status === "done" ? "done" : ""}`}
            onClick={() => (step.status === "done" ? undefined : complete(step.key))}
            disabled={busy || readOnly || step.status === "done" || plan.status === "completed"}
            title={readOnly ? t("role_readonly_note") : undefined}
            aria-label={step.status === "done" ? t("people_complete_label", { title: step.title }) : t("people_mark_complete", { title: step.title })}
          >
            {step.status === "done" ? <Check size={13} /> : null}
          </button>
          <div style={{ flex: 1 }}>
            <div style={{ fontWeight: 550 }}>{step.title}</div>
            <div className="small muted">
              {step.category} · {step.completed_by ? t("people_step_completed_by", { name: step.completed_by }) : t("people_step_waiting_hr")}
            </div>
          </div>
          <StatusPill tone={step.status === "done" ? "ok" : step.status === "skipped" ? "warn" : "neutral"} label={step.status} />
          {step.status !== "done" && step.status !== "skipped" && plan.status !== "completed" ? (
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
            await skip(skipFor.key, reason);
          }}
        />
      ) : null}
      {plan.status === "completed" ? (
        <div className="notice" style={{ marginTop: 12 }}>
          <Check size={15} />
          <div>{t("people_onboarding_complete")}</div>
        </div>
      ) : null}
    </div>
  );
}

function LeaveTab({
  employee,
  employees,
  onError,
  readOnly = false,
}: {
  employee: Employee;
  employees: Employee[];
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [days, setDays] = useState("2");
  const [start, setStart] = useState(businessToday());
  const [end, setEnd] = useState(businessToday());
  const [reason, setReason] = useState("");
  const [halfDay, setHalfDay] = useState<"none" | "start" | "end" | "single">("none");
  const [leaveTypeId, setLeaveTypeId] = useState("");
  const [newType, setNewType] = useState("");
  const [newTypeDays, setNewTypeDays] = useState("12");
  const [newTypePaid, setNewTypePaid] = useState(true);
  const [busy, setBusy] = useState(false);
  const [entitlementDays, setEntitlementDays] = useState("12");
  const [approveFor, setApproveFor] = useState<LeaveRequest | null>(null);
  const [rejectFor, setRejectFor] = useState<LeaveRequest | null>(null);
  const [cancelFor, setCancelFor] = useState<LeaveRequest | null>(null);

  const year = Number(businessToday().slice(0, 4));
  const types = useQuery({ queryKey: ["leave-types"], queryFn: () => command<LeaveType[]>("list_leave_types") });
  const balances = useQuery({
    queryKey: ["leave-balances", year],
    queryFn: () => command<LeaveBalance[]>("leave_balances", { year }),
  });
  const requests = useQuery({
    queryKey: ["leave-requests", employee.id],
    queryFn: () =>
      command<LeaveRequest[]>("list_leave_requests", { status: null, employee_id: employee.id }),
  });
  // Team coverage: approved leave overlapping the next 60 days, fetched
  // with a server-side window (the per-employee query above can never
  // show teammates by construction).
  const teamWindow = useMemo(() => {
    const from = new Date(`${businessToday()}T00:00:00Z`);
    const to = new Date(from);
    to.setUTCDate(to.getUTCDate() + 60);
    return {
      from: from.toISOString().slice(0, 10),
      to: to.toISOString().slice(0, 10),
    };
  }, []);
  const teamRequests = useQuery({
    queryKey: ["leave-requests-team", teamWindow.from],
    queryFn: () =>
      command<LeaveRequest[]>("list_leave_requests", {
        status: "approved",
        from_date: teamWindow.from,
        to_date: teamWindow.to,
      }),
  });
  const teamLeave = (teamRequests.data ?? [])
    .filter((request) => request.employee_id !== employee.id)
    .sort((a, b) => a.start_date.localeCompare(b.start_date));

  const employeeBalances = (balances.data ?? []).filter((balance) => balance.employee_id === employee.id);
  const employeeRequests = (requests.data ?? []).filter((request) => request.employee_id === employee.id);
  const effectiveType = leaveTypeId || types.data?.[0]?.id || "";
  const effectiveQuota =
    types.data?.find((type) => type.id === effectiveType)?.annual_quota_x2 ?? 24;
  useEffect(() => {
    setEntitlementDays(String(effectiveQuota / 2));
  }, [effectiveQuota, effectiveType]);

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["leave-balances"] }),
      queryClient.invalidateQueries({ queryKey: ["leave-requests"] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  async function ensureEntitlement() {
    if (readOnly) return;
    if (!effectiveType) return;
    const entitlement = Number(entitlementDays);
    if (!Number.isFinite(entitlement) || entitlement <= 0) {
      onError(t("people_entitlement_positive"));
      return;
    }
    setBusy(true);
    onError(null);
    try {
      await command("set_leave_entitlement", {
        employee_id: employee.id,
        leave_type_id: effectiveType,
        year,
        days: entitlement,
      });
      await refresh();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function calculateWorkdays() {
    setBusy(true);
    onError(null);
    try {
      const x2 = await command<number>("leave_workdays", {
        start,
        end,
        half_day_start: halfDay === "start" || halfDay === "single",
        half_day_end: halfDay === "end" || halfDay === "single",
      });
      setDays(String(x2 / 2));
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function record(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    onError(null);
    try {
      await command<LeaveView>("record_leave", {
        input: {
          employee_id: employee.id,
          leave_type_id: effectiveType,
          start_date: start,
          end_date: end,
          days_x2: Math.round(Number(days) * 2),
          reason,
          half_day_start: halfDay === "start" || halfDay === "single",
          half_day_end: halfDay === "end" || halfDay === "single",
        },
      });
      setReason("");
      await refresh();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function createType(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    if (!newType.trim()) return;
    setBusy(true);
    onError(null);
    try {
      await command("create_leave_type", { name: newType, days: Number(newTypeDays), paid: newTypePaid });
      setNewType("");
      await queryClient.invalidateQueries({ queryKey: ["leave-types"] });
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function decide(request: LeaveRequest, approve: boolean, note: string) {
    if (readOnly) return;
    setBusy(true);
    onError(null);
    try {
      await command<LeaveView>("decide_leave", {
        request_id: request.id,
        approve,
        note,
      });
      await refresh();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function cancel(request: LeaveRequest, reason: string) {
    if (readOnly) return;
    setBusy(true);
    onError(null);
    try {
      await command<LeaveView>("cancel_leave", {
        request_id: request.id,
        reason,
      });
      await refresh();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="grid" style={{ gap: 18 }}>
      <LeaveCalendarPanel />
      <section className="card card-pad">
        <div style={{ fontWeight: 620 }}>{t("people_leave_types")}</div>
        <div className="small muted">{t("people_leave_types_hint")}</div>
        <div className="row" style={{ gap: 8, flexWrap: "wrap", marginTop: 10 }}>
          {(types.data ?? []).map((type) => (
            <span className="pill" key={type.id}>{type.name} · {t("people_days_count", { count: type.annual_quota_x2 / 2 })} · {type.paid === false ? t("people_unpaid") : t("people_paid")}</span>
          ))}
        </div>
        <form className="row" style={{ gap: 8, marginTop: 10, flexWrap: "wrap" }} onSubmit={createType}>
          <input value={newType} onChange={(event) => setNewType(event.target.value)} placeholder={t("people_leave_type_name")} aria-label={t("people_leave_type_name_aria")} style={{ flex: 1, minWidth: 180 }} />
          <input type="number" min="1" max="365" value={newTypeDays} onChange={(event) => setNewTypeDays(event.target.value)} aria-label={t("people_annual_days_aria")} style={{ width: 90 }} />
          <label className="row small" style={{ gap: 6 }}>
            <input type="checkbox" checked={newTypePaid} onChange={(event) => setNewTypePaid(event.target.checked)} />
            {t("people_paid_label")}
          </label>
          <button className="btn sm" type="submit" disabled={busy || !newType.trim()}>{t("people_add_type")}</button>
        </form>
      </section>
      <div>
        <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
          <div style={{ fontWeight: 620 }}>{t("people_balances", { year })}</div>
          {employeeBalances.length === 0 ? (
            <div className="row" style={{ gap: 6 }}>
              <input
                type="number"
                min="1"
                step="1"
                value={entitlementDays}
                onChange={(event) => setEntitlementDays(event.target.value)}
                aria-label={t("people_entitlement_days_aria")}
                style={{ width: 76 }}
              />
              <button className="btn sm" onClick={ensureEntitlement} disabled={!effectiveType || busy}>
                {t("people_set_entitlement")}
              </button>
            </div>
          ) : null}
        </div>
        {employeeBalances.length === 0 ? (
          <div className="small muted">{t("people_no_entitlement_year")}</div>
        ) : (
          <div className="grid three-col">
            {employeeBalances.map((balance) => {
              const type = (types.data ?? []).find((item) => item.id === balance.leave_type_id);
              return (
                <div className="card card-pad" key={`${balance.leave_type_id}-${balance.year}`}>
                  <div className="small muted">{type?.name ?? t("people_leave_default")}</div>
                  <div style={{ fontSize: 24, fontWeight: 650, letterSpacing: "-0.03em" }}>
                    {formatDays(balance.entitled_x2 + balance.adjustment_x2 - balance.used_x2 - balance.pending_x2)}
                  </div>
                  <div className="small faint">
                    {t("people_used_pending", { used: formatDays(balance.used_x2), pending: formatDays(balance.pending_x2) })}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      <form onSubmit={record} className="grid" style={{ gap: 10 }}>
        <div className="row" style={{ justifyContent: "space-between" }}>
          <div style={{ fontWeight: 620 }}>{t("people_record_leave_on_behalf")}</div>
          <CalendarDays size={15} className="faint" />
        </div>
        <div className="form-grid">
          <Field label={t("people_leave_type")}>
            <select value={effectiveType} onChange={(event) => setLeaveTypeId(event.target.value)} required>
              {(types.data ?? []).map((type) => <option key={type.id} value={type.id}>{type.name}</option>)}
            </select>
          </Field>
          <Field label={t("people_days")} hint={t("people_days_hint")}>
            <div className="row" style={{ gap: 6 }}>
              <input type="number" step="0.5" min="0.5" value={days} onChange={(event) => setDays(event.target.value)} />
              <button className="btn sm" type="button" onClick={calculateWorkdays} disabled={busy || readOnly}>
                {t("people_auto")}
              </button>
            </div>
          </Field>
          <Field label={t("common_start")}>
            <input type="date" value={start} onChange={(event) => setStart(event.target.value)} />
          </Field>
          <Field label={t("common_end")}>
            <input type="date" value={end} onChange={(event) => setEnd(event.target.value)} />
          </Field>
          <Field label={t("common_reason")} span>
            <input value={reason} onChange={(event) => setReason(event.target.value)} placeholder={t("people_reason_placeholder")} required />
          </Field>
          <Field label={t("people_half_day")}>
            <select value={halfDay} onChange={(event) => setHalfDay(event.target.value as typeof halfDay)}>
              <option value="none">{t("people_full_days")}</option>
              <option value="single">{t("people_single_half")}</option>
              <option value="start">{t("people_half_start")}</option>
              <option value="end">{t("people_half_end")}</option>
            </select>
          </Field>
        </div>
        <div className="row">
          <button className="btn primary" type="submit" disabled={busy || !effectiveType || !reason}>
            <Plus size={15} /> {t("people_record_request")}
          </button>
          <span className="small faint">{t("people_hr_decides")}</span>
        </div>
      </form>

      <div>
        <div style={{ fontWeight: 620, marginBottom: 8 }}>{t("people_requests")}</div>
        {employeeRequests.length === 0 ? (
          <div className="small muted">{t("people_no_leave_for", { name: employee.full_name })}</div>
        ) : (
          <div className="card">
            {employeeRequests.map((request) => (
              <div className="list-row" key={request.id}>
                <span className="icon-box"><CalendarDays size={15} /></span>
                <div className="grow">
                  <div className="title">{formatDate(request.start_date)} → {formatDate(request.end_date)}</div>
                  <div className="meta">{formatDays(request.days_x2)} · {request.reason}</div>
                </div>
                <StatusPill
                  tone={request.status === "approved" ? "ok" : request.status === "pending" ? "warn" : "bad"}
                  label={request.status}
                />
                {request.status === "pending" ? (
                  <span className="row" style={{ gap: 6 }}>
                    <button className="btn sm primary" onClick={() => setApproveFor(request)} disabled={busy || readOnly}>{t("common_approve")}</button>
                    <button className="btn sm" onClick={() => setRejectFor(request)} disabled={busy || readOnly}>{t("common_reject")}</button>
                  </span>
                ) : request.status === "approved" ? (
                  <button className="btn sm" onClick={() => setCancelFor(request)} disabled={busy || readOnly}>{t("cancel")}</button>
                ) : null}
              </div>
            ))}
          </div>
        )}
      </div>
      <div>
        <div style={{ fontWeight: 620, marginBottom: 8 }}>{t("people_team_leave")}</div>
        <div className="card">
          {teamLeave
            .slice(0, 25)
            .map((request) => (
              <div className="list-row" key={`team-${request.id}`}>
                <span className="icon-box"><CalendarDays size={15} /></span>
                <div className="grow">
                  <div className="title">
                    {employees.find((item) => item.id === request.employee_id)?.full_name ?? request.employee_id}
                  </div>
                  <div className="meta">
                    {formatDate(request.start_date)} → {formatDate(request.end_date)} · {formatDays(request.days_x2)}
                  </div>
                </div>
                <StatusPill
                  tone={request.status === "approved" ? "ok" : request.status === "pending" ? "warn" : "bad"}
                  label={request.status}
                />
              </div>
            ))}
          {teamLeave.length === 0 ? (
            <div className="card-pad small muted">{t("people_no_team_leave")}</div>
          ) : teamLeave.length > 25 ? (
            <div className="card-pad small faint">
              {t("people_team_leave_showing", { shown: 25, total: teamLeave.length })}
            </div>
          ) : null}
        </div>
      </div>
      <div className="notice">
        <ArrowRight size={15} />
        <div>{t("people_leave_notice")}</div>
      </div>
      {approveFor ? (
        <ConfirmDialog
          title={t("people_leave_approve_title")}
          body={t("people_leave_decide_body", {
            name: employee.full_name,
            range: `${formatDate(approveFor.start_date)} → ${formatDate(approveFor.end_date)}`,
            days: formatDays(approveFor.days_x2),
          })}
          confirmLabel={t("common_approve")}
          busy={busy}
          onClose={() => setApproveFor(null)}
          onConfirm={() => {
            const request = approveFor;
            setApproveFor(null);
            void decide(request, true, "approved by HR");
          }}
        />
      ) : null}
      {rejectFor ? (
        <ReasonDialog
          title={t("people_leave_reject_title")}
          body={t("people_leave_decide_body", {
            name: employee.full_name,
            range: `${formatDate(rejectFor.start_date)} → ${formatDate(rejectFor.end_date)}`,
            days: formatDays(rejectFor.days_x2),
          })}
          confirmLabel={t("common_reject")}
          danger
          onClose={() => setRejectFor(null)}
          onSubmit={async (reason) => {
            await decide(rejectFor, false, reason);
          }}
        />
      ) : null}
      {cancelFor ? (
        <ReasonDialog
          title={t("people_leave_cancel_title")}
          body={t("people_leave_decide_body", {
            name: employee.full_name,
            range: `${formatDate(cancelFor.start_date)} → ${formatDate(cancelFor.end_date)}`,
            days: formatDays(cancelFor.days_x2),
          })}
          confirmLabel={t("cancel")}
          danger
          onClose={() => setCancelFor(null)}
          onSubmit={async (reason) => {
            await cancel(cancelFor, reason);
          }}
        />
      ) : null}
    </div>
  );
}

function LeaveCalendarPanel() {
  const t = useT();
  const today = businessToday();
  const [year, setYear] = useState(Number(today.slice(0, 4)));
  const [month, setMonth] = useState(Number(today.slice(5, 7)));
  const calendar = useQuery({
    queryKey: ["leave-calendar", year, month],
    queryFn: () => command<LeaveCalendar>("leave_calendar", { year, month }),
  });
  const data = calendar.data;
  const shift = (delta: number) => {
    const next = new Date(Date.UTC(year, month - 1 + delta, 1));
    setYear(next.getUTCFullYear());
    setMonth(next.getUTCMonth() + 1);
  };
  const leading = data?.days[0] ? (new Date(`${data.days[0].date}T00:00:00Z`).getUTCDay() + 6) % 7 : 0;
  return (
    <section className="card">
      <div className="card-head">
        <h2>{t("people_leave_calendar")}</h2>
        <span className="sub">
          {data ? t("people_leave_calendar_meta", { approved: data.approved_requests, pending: data.pending_requests }) : t("loading")}
        </span>
        <div className="row" style={{ gap: 6, marginLeft: "auto" }}>
          <button className="btn sm" type="button" onClick={() => shift(-1)} aria-label={t("people_prev_month")}>
            <ChevronRight size={14} style={{ transform: "rotate(180deg)" }} />
          </button>
          <span className="small" style={{ minWidth: 120, textAlign: "center" }}>
            {formatMonthYear(year, month)}
          </span>
          <button className="btn sm" type="button" onClick={() => shift(1)} aria-label={t("people_next_month")}>
            <ChevronRight size={14} />
          </button>
        </div>
      </div>
      <div className="card-pad">
        {calendar.isError ? <ErrorBox>{errorMessage(calendar.error)}</ErrorBox> : null}
        <div className="leave-calendar" role="grid" aria-label={t("people_leave_calendar")}>
          {[
            t("people_weekday_mon"),
            t("people_weekday_tue"),
            t("people_weekday_wed"),
            t("people_weekday_thu"),
            t("people_weekday_fri"),
            t("people_weekday_sat"),
            t("people_weekday_sun"),
          ].map((label) => (
            <div className="leave-calendar-head" key={label} role="columnheader">{label}</div>
          ))}
          {Array.from({ length: leading }, (_, index) => (
            <div key={`blank-${index}`} className="leave-calendar-blank" />
          ))}
          {(data?.days ?? []).map((day) => {
            const entries = [...day.approved, ...day.pending];
            return (
              <div
                key={day.date}
                className={`leave-calendar-day ${day.working_day ? "" : "off"} ${day.holiday ? "holiday" : ""}`}
                role="gridcell"
                aria-label={`${day.date}${day.holiday ? `, ${day.holiday}` : ""}`}
              >
                <div className="row" style={{ justifyContent: "space-between" }}>
                  <span className="small" style={{ fontWeight: 600 }}>{Number(day.date.slice(8, 10))}</span>
                  {day.holiday ? <span className="pill" style={{ fontSize: 10 }}>{t("people_holiday")}</span> : null}
                </div>
                {day.holiday ? <div className="leave-calendar-holiday">{day.holiday}</div> : null}
                {entries.slice(0, 3).map((entry) => (
                  <div
                    key={`${entry.request_id}-${entry.status}`}
                    className={`leave-chip ${entry.status}`}
                    title={`${entry.employee_name} · ${entry.leave_type}${entry.half_day ? " (half day)" : ""}`}
                  >
                    {entry.employee_name.split(" ")[0]}
                  </div>
                ))}
                {entries.length > 3 ? <div className="small muted">{t("people_more", { count: entries.length - 3 })}</div> : null}
              </div>
            );
          })}
        </div>
        <div className="small faint" style={{ marginTop: 8 }}>
          {t("people_leave_calendar_hint")}
        </div>
      </div>
    </section>
  );
}

function Fact({ k, v }: { k: string; v: string }) {
  return (
    <div className="fact">
      <div className="k">{k}</div>
      <div className="v">{v}</div>
    </div>
  );
}

function EditEmployeeDialog({
  employee,
  onClose,
  onSaved,
}: {
  employee: Employee;
  onClose: () => void;
  onSaved: () => Promise<void>;
}) {
  const t = useT();
  const [manager, setManager] = useState<Employee | null>(null);
  // A failed manager lookup must NEVER silently clear the stored
  // manager on save: track the failure, block save, and only send a
  // new manager_id when the operator actually picked someone (or
  // explicitly cleared the picker).
  const [managerLookupFailed, setManagerLookupFailed] = useState(false);
  const [managerTouched, setManagerTouched] = useState(false);
  useEffect(() => {
    if (!employee.manager_id) {
      setManager(null);
      setManagerLookupFailed(false);
      return;
    }
    let cancelled = false;
    void command<Employee>("employee", { employee_id: employee.manager_id })
      .then((found) => {
        if (!cancelled) {
          setManager(found);
          setManagerLookupFailed(false);
        }
      })
      .catch(() => {
        if (!cancelled) setManagerLookupFailed(true);
      });
    return () => {
      cancelled = true;
    };
  }, [employee.manager_id]);
  const [shiftId, setShiftId] = useState(employee.shift_id ?? "");
  const shifts = useQuery({
    queryKey: ["shifts"],
    queryFn: () => command<Shift[]>("list_shifts"),
  });
  const [fullName, setFullName] = useState(employee.full_name);
  const [employeeNo, setEmployeeNo] = useState(employee.employee_no);
  const [title, setTitle] = useState(employee.job_title);
  const [unit, setUnit] = useState(employee.org_unit);
  const [email, setEmail] = useState(employee.email ?? "");
  const [phone, setPhone] = useState(employee.phone ?? "");
  const [status, setStatus] = useState(employee.status);
  const [hireDate, setHireDate] = useState(employee.hire_date);
  const [endDate, setEndDate] = useState(employee.end_date ?? "");
  const [birthDate, setBirthDate] = useState(employee.birth_date ?? "");
  const [ptkp, setPtkp] = useState(employee.ptkp_status ?? "TK/0");
  const [dependents, setDependents] = useState(String(employee.dependents));
  const [jkk, setJkk] = useState(String(employee.jkk_risk_class ?? 1));
  const [npwp, setNpwp] = useState(employee.npwp ?? "");
  const [bankName, setBankName] = useState(employee.bank_name ?? "");
  const [bankAccount, setBankAccount] = useState(employee.bank_account ?? "");
  const [bpjsKes, setBpjsKes] = useState(employee.bpjs_kesehatan_no ?? "");
  const [bpjsTk, setBpjsTk] = useState(employee.bpjs_ketenagakerjaan_no ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command<Employee>("update_employee", {
        employee_id: employee.id,
        input: {
          version: employee.version,
          employee_no: employeeNo,
          full_name: fullName,
          preferred_name: employee.preferred_name,
          email: email || null,
          phone: phone || null,
          job_title: title,
          org_unit: unit,
          manager_id: managerTouched ? (manager?.id ?? null) : (employee.manager_id ?? null),
          shift_id: shiftId || null,
          status,
          hire_date: hireDate,
          end_date: endDate || null,
          birth_date: birthDate || null,
          ptkp_status: ptkp || null,
          dependents: Number(dependents),
          jkk_risk_class: jkk ? Number(jkk) : null,
          npwp: npwp || null,
          bank_name: bankName || null,
          bank_account: bankAccount || null,
          bpjs_kesehatan_no: bpjsKes || null,
          bpjs_ketenagakerjaan_no: bpjsTk || null,
        },
      });
      await onSaved();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("people_edit_title", { name: employee.full_name })}
      subtitle={t("people_edit_subtitle")}
      onClose={onClose}
      wide
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="edit-employee-form" type="submit" disabled={busy || !fullName || !title || managerLookupFailed}>
            {busy ? t("common_saving") : t("common_save_changes")}
          </button>
        </>
      }
    >
      <form id="edit-employee-form" className="form-grid" onSubmit={submit}>
        <Field label={t("common_employee_number")}><input value={employeeNo} onChange={(event) => setEmployeeNo(event.target.value)} required /></Field>
        <Field label={t("people_full_name")}><input value={fullName} onChange={(event) => setFullName(event.target.value)} required /></Field>
        <Field label={t("people_job_title")}><input value={title} onChange={(event) => setTitle(event.target.value)} required /></Field>
        <Field label={t("common_department")}><input value={unit} onChange={(event) => setUnit(event.target.value)} required /></Field>
        <Field label={t("people_manager")} hint={t("people_manager_hint")}>
          <EmployeePicker
            value={manager}
            onChange={(next) => {
              setManager(next);
              setManagerTouched(true);
              setManagerLookupFailed(false);
            }}
          />
          {managerLookupFailed ? <p className="field-error">{t("people_manager_lookup_failed")}</p> : null}
        </Field>
        <Field label={t("people_shift")}>
          <select value={shiftId} onChange={(event) => setShiftId(event.target.value)}>
            <option value="">{t("people_shift_default")}</option>
            {(shifts.data ?? []).map((shift) => (
              <option key={shift.id} value={shift.id}>{shift.name}</option>
            ))}
          </select>
        </Field>
        <Field label={t("people_email")}><input type="email" value={email} onChange={(event) => setEmail(event.target.value)} /></Field>
        <Field label={t("people_phone")}><input value={phone} onChange={(event) => setPhone(event.target.value)} /></Field>
        <Field label={t("people_status")} hint={employee.status === "exited" ? t("people_status_exited_note") : undefined}>
          <select value={status} disabled={employee.status === "exited"} onChange={(event) => setStatus(event.target.value as Employee["status"])}>
            <option value="active">{t("people_status_active")}</option>
            <option value="probation">{t("people_status_probation")}</option>
            <option value="notice">{t("people_status_notice")}</option>
            {employee.status === "exited" ? <option value="exited">{t("people_status_exited")}</option> : null}
          </select>
        </Field>
        <Field label={t("people_fact_hire_date")}><input type="date" value={hireDate} onChange={(event) => setHireDate(event.target.value)} required /></Field>
        <Field label={t("people_end_date")} hint={t("people_end_date_hint")}><input type="date" value={endDate} onChange={(event) => setEndDate(event.target.value)} /></Field>
        <Field label={t("people_birth_date")}><input type="date" value={birthDate} onChange={(event) => setBirthDate(event.target.value)} /></Field>
        <Field label={t("people_ptkp_status")} hint={t("people_ptkp_hint")}><input value={ptkp} onChange={(event) => setPtkp(event.target.value)} /></Field>
        <Field label={t("people_dependents_label")}><input type="number" min="0" max="3" value={dependents} onChange={(event) => setDependents(event.target.value)} /></Field>
        <Field label={t("people_jkk_risk_class")}>
          <select value={jkk} onChange={(event) => setJkk(event.target.value)}>
            {[1, 2, 3, 4, 5].map((value) => <option key={value} value={value}>{t("people_class", { value })}</option>)}
          </select>
        </Field>
        <Field label={t("people_npwp")}><input value={npwp} onChange={(event) => setNpwp(event.target.value)} /></Field>
        <Field label={t("people_bank")}><input value={bankName} onChange={(event) => setBankName(event.target.value)} /></Field>
        <Field label={t("people_bank_account")}><input value={bankAccount} onChange={(event) => setBankAccount(event.target.value)} /></Field>
        <Field label="BPJS Kesehatan"><input value={bpjsKes} onChange={(event) => setBpjsKes(event.target.value)} /></Field>
        <Field label="BPJS Ketenagakerjaan"><input value={bpjsTk} onChange={(event) => setBpjsTk(event.target.value)} /></Field>
        {error ? <div className="span-2"><ErrorBox>{error}</ErrorBox></div> : null}
      </form>
    </Modal>
  );
}

function CreateEmployeeDialog({
  onClose,
  onCreated,
  onWarning,
}: {
  onClose: () => void;
  onCreated: (employee: Employee) => Promise<void>;
  onWarning?: (message: string) => void;
}) {
  const t = useT();
  const [employeeNo, setEmployeeNo] = useState("");
  const [name, setName] = useState("");
  const [title, setTitle] = useState("");
  const [unit, setUnit] = useState("");
  const [email, setEmail] = useState("");
  const [hireDate, setHireDate] = useState(businessToday());
  const [dependents, setDependents] = useState("0");
  const [jkk, setJkk] = useState("1");
  const [bankName, setBankName] = useState("");
  const [bankAccount, setBankAccount] = useState("");
  const [ptkp, setPtkp] = useState("TK/0");
  const [baseSalary, setBaseSalary] = useState("");
  const [fixedAllowances, setFixedAllowances] = useState("");
  const [contractKind, setContractKind] = useState<Contract["kind"]>("permanent");
  const [contractEnd, setContractEnd] = useState("");
  const [leaveTypeId, setLeaveTypeId] = useState("");
  const [entitlementDays, setEntitlementDays] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const leaveTypes = useQuery({
    queryKey: ["leave-types"],
    queryFn: () => command<LeaveType[]>("list_leave_types"),
  });

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const employee = await command<Employee>("create_employee", {
        input: {
          employee_no: employeeNo,
          full_name: name,
          job_title: title,
          org_unit: unit,
          hire_date: hireDate,
          email: email || null,
          phone: null,
          ptkp_status: ptkp.trim() || "TK/0",
          dependents: Number(dependents),
          jkk_risk_class: Number(jkk),
          bank_name: bankName,
          bank_account: bankAccount || null,
        },
      });
      // Payroll-ready follow-ups in the same breath: compensation,
      // contract, and leave entitlement land with the record instead
      // of surfacing later as preview blockers. A failed follow-up
      // never eats the created employee — it warns and the operator
      // lands on the record to fix it there.
      const problems: string[] = [];
      const follow = async (label: string, action: () => Promise<unknown>) => {
        try {
          await action();
        } catch (caught) {
          problems.push(`${label}: ${errorMessage(caught)}`);
        }
      };
      const rupiah = (value: string) => Math.round(Number(value || 0) * 100);
      if (baseSalary.trim() !== "" || fixedAllowances.trim() !== "") {
        await follow(t("people_create_follow_compensation"), () =>
          command("set_compensation", {
            input: {
              employee_id: employee.id,
              effective_from: hireDate,
              base_salary: rupiah(baseSalary),
              fixed_allowances: rupiah(fixedAllowances),
              variable_allowances: 0,
            },
          }),
        );
      }
      await follow(t("people_create_follow_contract"), () =>
        command("create_contract", {
          input: {
            employee_id: employee.id,
            kind: contractKind,
            start_date: hireDate,
            end_date: contractEnd || null,
          },
        }),
      );
      if (leaveTypeId && entitlementDays.trim() !== "") {
        await follow(t("people_create_follow_entitlement"), () =>
          command("set_leave_entitlement", {
            employee_id: employee.id,
            leave_type_id: leaveTypeId,
            year: Number(hireDate.slice(0, 4)),
            days: Number(entitlementDays),
          }),
        );
      }
      if (problems.length > 0) {
        onWarning?.(`${t("people_create_partial")} ${problems.join("; ")}`);
      }
      await onCreated(employee);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("people_create_title")}
      subtitle={t("people_create_subtitle")}
      onClose={onClose}
      wide
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="employee-form" type="submit" disabled={busy || !name || !title || (contractKind === "fixed_term" && !contractEnd)}>
            {busy ? t("common_saving") : t("people_create_record")}
            <ArrowRight size={15} />
          </button>
        </>
      }
    >
      <form id="employee-form" className="form-grid" onSubmit={submit}>
        <Field label={t("common_employee_number")}>
          <input value={employeeNo} onChange={(event) => setEmployeeNo(event.target.value)} required placeholder="E-001" />
        </Field>
        <Field label={t("people_full_name")}>
          <input value={name} onChange={(event) => setName(event.target.value)} required autoFocus />
        </Field>
        <Field label={t("people_job_title")}>
          <input value={title} onChange={(event) => setTitle(event.target.value)} required />
        </Field>
        <Field label={t("common_department")}>
          <input value={unit} onChange={(event) => setUnit(event.target.value)} required placeholder={t("people_unit_placeholder")} />
        </Field>
        <Field label={t("people_email")}>
          <input type="email" value={email} onChange={(event) => setEmail(event.target.value)} />
        </Field>
        <Field label={t("people_fact_hire_date")}>
          <input type="date" value={hireDate} onChange={(event) => setHireDate(event.target.value)} required />
        </Field>
        <Field label={t("people_dependents_label")} hint={t("people_dependents_hint")}>
          <input type="number" min="0" max="10" value={dependents} onChange={(event) => setDependents(event.target.value)} />
        </Field>
        <Field label={t("people_fact_jkk")} hint={t("people_jkk_hint")}>
          <select value={jkk} onChange={(event) => setJkk(event.target.value)}>
            {[1, 2, 3, 4, 5].map((value) => <option key={value} value={value}>{t("people_class", { value })}</option>)}
          </select>
        </Field>
        <Field label={t("people_bank")}>
          <input value={bankName} onChange={(event) => setBankName(event.target.value)} />
        </Field>
        <Field label={t("people_bank_account")}>
          <input value={bankAccount} onChange={(event) => setBankAccount(event.target.value)} />
        </Field>
        <Field label={t("people_ptkp_status")} hint={t("people_ptkp_hint")}>
          <input value={ptkp} onChange={(event) => setPtkp(event.target.value)} />
        </Field>
        <Field label={t("people_base_salary")} hint={t("people_create_payroll_hint")}>
          <input type="number" min="0" value={baseSalary} onChange={(event) => setBaseSalary(event.target.value)} placeholder="8000000" />
        </Field>
        <Field label={t("people_create_allowances")}>
          <input type="number" min="0" value={fixedAllowances} onChange={(event) => setFixedAllowances(event.target.value)} placeholder="1000000" />
        </Field>
        <Field label={t("people_contract_kind")}>
          <select value={contractKind} onChange={(event) => setContractKind(event.target.value as Contract["kind"])}>
            <option value="permanent">{t("people_contract_permanent")}</option>
            <option value="fixed_term">{t("people_contract_fixed_term")}</option>
            <option value="probation">{t("people_contract_probation")}</option>
            <option value="intern">{t("people_contract_intern")}</option>
          </select>
        </Field>
        <Field label={t("common_end")} hint={contractKind === "fixed_term" ? t("people_create_contract_end_hint") : undefined}>
          <input type="date" value={contractEnd} onChange={(event) => setContractEnd(event.target.value)} />
        </Field>
        <Field label={t("people_create_leave_type")} hint={t("people_create_entitlement_hint")}>
          <select value={leaveTypeId} onChange={(event) => setLeaveTypeId(event.target.value)}>
            <option value="">{t("people_create_no_entitlement")}</option>
            {(leaveTypes.data ?? []).map((leaveType) => (
              <option key={leaveType.id} value={leaveType.id}>{leaveType.name}</option>
            ))}
          </select>
        </Field>
        <Field label={t("people_create_entitlement_days")}>
          <input type="number" min="0" max="365" value={entitlementDays} onChange={(event) => setEntitlementDays(event.target.value)} disabled={!leaveTypeId} />
        </Field>
        {error ? <div className="span-2"><ErrorBox>{error}</ErrorBox></div> : null}
      </form>
    </Modal>
  );
}
