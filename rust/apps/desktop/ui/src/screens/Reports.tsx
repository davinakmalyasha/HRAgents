import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { BarChart3, Download } from "lucide-react";
import { QueryState } from "../components/ui";
import { businessToday, command, csvCell, downloadText, formatIdr, senToDecimalString } from "../api";
import type { Job, RankedApplication } from "../types";
import type { Surface } from "../nav";
import { useT } from "../i18n";

interface CompanyReport {
  headcount: { org_unit: string; active: number }[];
  total_active: number;
  payroll_cost: { year: number; month: number; employees: number; net_sen: number }[];
  payroll_cost_truncated?: boolean;
  leave_recap: { employee_id: string; employee_no: string; full_name: string; approved: number; pending: number }[];
  hiring_funnel: { job_id: string; title: string; applied: number; interviewed: number; offered: number; hired: number }[];
}

function exportCsv(filename: string, headers: string[], rows: string[][]) {
  const body = [headers.map(csvCell).join(","), ...rows.map((row) => row.map(csvCell).join(","))].join("\n");
  downloadText(filename, body, "text/csv;charset=utf-8");
}

export function Reports({ onNavigate }: { onNavigate?: (surface: Surface, id?: string) => void }) {
  const t = useT();
  const [year, setYear] = useState("");
  const currentYear = Number(businessToday().slice(0, 4));
  const report = useQuery({
    queryKey: ["company-report", year],
    queryFn: () => command<CompanyReport>("company_report", { year: year ? Number(year) : null }),
  });
  const org = useQuery({ queryKey: ["org-tree"], queryFn: () => command<[string, string, string][]>("org_tree") });
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: () => command<Job[]>("list_jobs") });
  const [jobId, setJobId] = useState("");
  const shortlist = useQuery({
    queryKey: ["shortlist", jobId],
    queryFn: () => command<RankedApplication[]>("rank_applications", { job_id: jobId }),
    enabled: Boolean(jobId),
  });
  const data = report.data;
  const orgRows = org.data ?? [];

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("reports_heading")}</h1>
          <p>{t("reports_subtitle")}</p>
        </div>
        <div className="page-actions">
          <label className="small">
            {t("reports_year_filter")}{" "}
            <select value={year} onChange={(event) => setYear(event.target.value)} aria-label={t("reports_year_filter")}>
              <option value="">{t("reports_year_all")}</option>
              {[0, 1, 2, 3, 4].map((back) => (
                <option key={currentYear - back} value={currentYear - back}>{currentYear - back}</option>
              ))}
            </select>
          </label>
          <span className="pill"><BarChart3 size={11} /> {t("reports_read_only")}</span>
          <button
            className="btn sm"
            disabled={!data}
            onClick={() => {
              if (!data) return;
              exportCsv("headcount-by-unit.csv", ["org_unit", "active"], data.headcount.map((row) => [row.org_unit, String(row.active)]));
            }}
          >
            <Download size={13} /> {t("reports_export_headcount")}
          </button>
          <button
            className="btn sm"
            disabled={!data}
            onClick={() => {
              if (!data) return;
              exportCsv(
                "payroll-cost-by-month.csv",
                ["period", "employees", "net_idr"],
                data.payroll_cost.map((row) => [`${row.year}-${String(row.month).padStart(2, "0")}`, String(row.employees), senToDecimalString(row.net_sen)]),
              );
            }}
          >
            <Download size={13} /> {t("reports_export_payroll")}
          </button>
          <button
            className="btn sm"
            disabled={!data}
            onClick={() => {
              if (!data) return;
              exportCsv(
                "leave-recap.csv",
                ["employee_no", "full_name", "approved", "pending"],
                data.leave_recap.map((row) => [row.employee_no, row.full_name, String(row.approved), String(row.pending)]),
              );
            }}
          >
            <Download size={13} /> {t("reports_export_leave")}
          </button>
        </div>
      </div>
      <QueryState
        isLoading={report.isLoading}
        isError={report.isError}
        error={report.error}
        onRetry={() => void report.refetch()}
        empty={Boolean(data && data.total_active === 0 && data.payroll_cost.length === 0 && data.leave_recap.length === 0)}
        emptyTitle={t("reports_empty_title")}
        emptyBody={t("reports_empty_body")}
      >
        {data ? (
          <div className="grid two-col">
            <div className="grid" style={{ gap: 16, alignContent: "start" }}>
              <section className="card card-pad">
                <h2 className="section-title">{t("reports_headcount", { count: data.total_active })}</h2>
                <ul className="small report-list">
                  {data.headcount.map((row) => (
                    <li key={row.org_unit}>{row.org_unit}: {row.active}</li>
                  ))}
                </ul>
              </section>
              <section className="card card-pad">
                <h2 className="section-title">{t("reports_org_title", { count: orgRows.length })}</h2>
                <QueryState
                  isLoading={org.isLoading}
                  isError={org.isError}
                  error={org.error}
                  onRetry={() => void org.refetch()}
                  empty={orgRows.length === 0}
                  emptyTitle={t("reports_org_empty")}
                >
                  <ul className="small report-list" style={{ maxHeight: 320, overflowY: "auto", margin: 0 }}>
                    {orgRows.map(([no, name, unit]) => (
                      <li key={no}>{name} — {unit} ({no})</li>
                    ))}
                  </ul>
                </QueryState>
              </section>
            </div>
            <div className="grid" style={{ gap: 16, alignContent: "start" }}>
              <section className="card card-pad">
                <h2 className="section-title">{t("reports_payroll_cost")}</h2>
                <ul className="small report-list">
                  {data.payroll_cost.map((row) => (
                    <li key={`${row.year}-${row.month}`}>
                      <button
                        className="btn ghost sm"
                        style={{ padding: 0, height: "auto" }}
                        onClick={() => onNavigate?.("pay")}
                        title={t("reports_open_payroll")}
                      >
                        {t("reports_payroll_row", { period: `${row.year}-${String(row.month).padStart(2, "0")}`, count: row.employees, amount: formatIdr(row.net_sen) })}
                      </button>
                    </li>
                  ))}
                  {data.payroll_cost.length === 0 ? <li className="faint">{t("reports_no_runs")}</li> : null}
                  {data.payroll_cost_truncated ? <li className="faint">{t("reports_payroll_latest")}</li> : null}
                </ul>
              </section>
              <section className="card card-pad">
                <h2 className="section-title">{t("reports_hiring_funnel")}</h2>
                <ul className="small report-list">
                  {data.hiring_funnel.map((row) => (
                    <li key={row.job_id}>
                      <button
                        className="btn ghost sm"
                        style={{ padding: 0, height: "auto" }}
                        onClick={() => onNavigate?.("hire", row.job_id)}
                      >
                        {t("reports_funnel_row", { title: row.title, applied: row.applied, interviewed: row.interviewed, offered: row.offered, hired: row.hired })}
                      </button>
                    </li>
                  ))}
                </ul>
              </section>
              <section className="card card-pad">
                <h2 className="section-title">{t("reports_ranked_shortlist")}</h2>
                <label className="small" style={{ marginBottom: 8 }}>{t("reports_job")}
                  <select value={jobId} onChange={(e) => setJobId(e.target.value)}>
                    <option value="">{t("common_select")}</option>
                    {(jobs.data ?? []).map((job) => (
                      <option key={job.id} value={job.id}>{job.title}</option>
                    ))}
                  </select>
                  {jobId && (shortlist.data ?? []).length > 0 ? (
                    <button
                      className="btn sm"
                      style={{ marginLeft: 8 }}
                      onClick={() =>
                        exportCsv(
                          "ranked-shortlist.csv",
                          ["rank", "candidate", "stage", "score_pct", "flags"],
                          (shortlist.data ?? []).map((row, index) => [
                            String(index + 1),
                            row.candidate_name,
                            row.stage,
                            row.overall_bp != null ? String(row.overall_bp / 100) : "",
                            row.flags.join("; "),
                          ]),
                        )
                      }
                    >
                      <Download size={13} /> {t("reports_export_shortlist")}
                    </button>
                  ) : null}
                </label>
                <QueryState
                  isLoading={Boolean(jobId) && shortlist.isLoading}
                  isError={shortlist.isError}
                  error={shortlist.error}
                  onRetry={() => void shortlist.refetch()}
                  empty={Boolean(jobId) && (shortlist.data ?? []).length === 0}
                  emptyTitle={t("reports_no_applications")}
                >
                  <ul className="small report-list">
                    {(shortlist.data ?? []).map((row, index) => (
                      <li key={row.application_id}>
                        <button
                          className="btn ghost sm"
                          style={{ padding: 0, height: "auto" }}
                          onClick={() => onNavigate?.("hire", row.application_id)}
                        >
                          #{index + 1} {row.candidate_name} · {row.stage.replaceAll("_", " ")}
                          {row.overall_bp != null ? ` · ${(row.overall_bp / 100).toFixed(1)}%` : ` · ${t("reports_not_scored")}`}
                          {row.flags.length > 0 ? ` · ${t("reports_flags", { flags: row.flags.join(", ") })}` : null}
                        </button>
                      </li>
                    ))}
                  </ul>
                </QueryState>
              </section>
              <section className="card card-pad">
                <h2 className="section-title">{t("reports_leave")}</h2>
                <ul className="small report-list" style={{ maxHeight: 380, overflowY: "auto", margin: 0 }}>
                  {data.leave_recap.map((row) => (
                    <li key={row.employee_id}>
                      <button
                        className="btn ghost sm"
                        style={{ padding: 0, height: "auto" }}
                        onClick={() => onNavigate?.("people", row.employee_id)}
                      >
                        {t("reports_leave_row", { name: row.full_name, approved: row.approved, pending: row.pending })}
                      </button>
                    </li>
                  ))}
                  {data.leave_recap.length === 0 ? <li className="faint">{t("reports_no_leave")}</li> : null}
                </ul>
              </section>
            </div>
          </div>
        ) : null}
      </QueryState>
    </>
  );
}
