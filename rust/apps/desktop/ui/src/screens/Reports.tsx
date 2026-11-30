import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { BarChart3 } from "lucide-react";
import { ErrorBox, errorMessage } from "../components/ui";
import { command, formatIdr } from "../api";
import type { Job, RankedApplication } from "../types";
import { useT } from "../i18n";

interface CompanyReport {
  headcount: { org_unit: string; active: number }[];
  total_active: number;
  payroll_cost: { year: number; month: number; employees: number; net_sen: number }[];
  leave_recap: { employee_id: string; employee_no: string; full_name: string; approved: number; pending: number }[];
  hiring_funnel: { job_id: string; title: string; applied: number; interviewed: number; offered: number; hired: number }[];
}

export function Reports() {
  const t = useT();
  const report = useQuery({ queryKey: ["company-report"], queryFn: () => command<CompanyReport>("company_report") });
  const org = useQuery({ queryKey: ["org-tree"], queryFn: () => command<[string, string, string][]>("org_tree") });
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: () => command<Job[]>("list_jobs") });
  const [jobId, setJobId] = useState("");
  const shortlist = useQuery({
    queryKey: ["shortlist", jobId],
    queryFn: () => command<RankedApplication[]>("rank_applications", { job_id: jobId }),
    enabled: Boolean(jobId),
  });
  const data = report.data;

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("reports_heading")}</h1>
          <p>{t("reports_subtitle")}</p>
        </div>
        <div className="page-actions"><span className="pill"><BarChart3 size={11} /> {t("reports_read_only")}</span></div>
      </div>
      {report.isError ? (
        <div className="grid" style={{ gap: 10 }}>
          <ErrorBox>{t("reports_load_error", { error: errorMessage(report.error) })}</ErrorBox>
          <button className="btn sm" style={{ width: "fit-content" }} onClick={() => void report.refetch()}>{t("retry")}</button>
        </div>
      ) : !data ? (
        <div className="empty">{t("loading")}</div>
      ) : (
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
              <h2 className="section-title">{t("reports_org_first", { label: t("reports_first_50") })}</h2>
              <ul className="small report-list">
                {(org.data ?? []).slice(0, 50).map(([no, name, unit]) => (
                  <li key={no}>{name} — {unit} ({no})</li>
                ))}
              </ul>
            </section>
          </div>
          <div className="grid" style={{ gap: 16, alignContent: "start" }}>
            <section className="card card-pad">
              <h2 className="section-title">{t("reports_payroll_cost")}</h2>
              <ul className="small report-list">
                {data.payroll_cost.map((row, i) => (
                  <li key={i}>{t("reports_payroll_row", { period: `${row.year}-${String(row.month).padStart(2, "0")}`, count: row.employees, amount: formatIdr(row.net_sen) })}</li>
                ))}
                {data.payroll_cost.length === 0 ? <li className="faint">{t("reports_no_runs")}</li> : null}
              </ul>
            </section>
            <section className="card card-pad">
              <h2 className="section-title">{t("reports_hiring_funnel")}</h2>
              <ul className="small report-list">
                {data.hiring_funnel.map((row) => (
                  <li key={row.job_id}>{t("reports_funnel_row", { title: row.title, applied: row.applied, interviewed: row.interviewed, offered: row.offered, hired: row.hired })}</li>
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
              </label>
              <ul className="small report-list">
                {(shortlist.data ?? []).map((row, index) => (
                  <li key={row.application_id}>
                    #{index + 1} {row.candidate_name} · {row.stage.replaceAll("_", " ")}
                    {row.overall_bp != null ? ` · ${(row.overall_bp / 100).toFixed(1)}%` : ` · ${t("reports_not_scored")}`}
                    {row.flags.length > 0 ? ` · ${t("reports_flags", { flags: row.flags.join(", ") })}` : null}
                  </li>
                ))}
                {jobId && (shortlist.data ?? []).length === 0 ? <li className="faint">{t("reports_no_applications")}</li> : null}
              </ul>
            </section>
            <section className="card card-pad">
              <h2 className="section-title">{t("reports_leave")}</h2>
              <ul className="small report-list">
                {data.leave_recap.map((row) => (
                  <li key={row.employee_id}>{t("reports_leave_row", { name: row.full_name, approved: row.approved, pending: row.pending })}</li>
                ))}
                {data.leave_recap.length === 0 ? <li className="faint">{t("reports_no_leave")}</li> : null}
              </ul>
            </section>
          </div>
        </div>
      )}
    </>
  );
}
