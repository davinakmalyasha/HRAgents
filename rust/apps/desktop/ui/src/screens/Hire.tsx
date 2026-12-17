import { useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowRight,
  Briefcase,
  CheckCircle2,
  Download,
  FileSearch,
  Mail,
  MapPin,
  ShieldAlert,
  Sparkles,
  Upload,
} from "lucide-react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { bytesToBase64, command, formatDate, formatDateTime, shortRef } from "../api";
import { DocumentVault } from "./Documents";
import { ConsentLine } from "./Compliance";
import {
  CandidatePacketSection,
  DckSection,
  FadSection,
  FeedbackSection,
  FinalReviewSection,
  JobBoardExportSection,
  MessageSection,
  OfferSection,
  PendingApprovalsSection,
  PsikotesSection,
  RecommendationSection,
  ScheduleSection,
  TalentPoolControl,
} from "./HireWorkflow";
import { InterviewSection } from "./InterviewSection";
import { usePersistedState } from "../usePersistedState";
import type {
  Application,
  Candidate,
  Document,
  Evaluation,
  Job,
  JobRequisitionInput,
  Rubric,
  SessionView,
  Page,
  WebImportOutcome,
} from "../types";
import { ErrorBox, Field, Modal, QueryState, ReasonDialog, ScoreBar, StatusPill, PasswordField, errorMessage, useToast } from "../components/ui";
import { useStatusLabel } from "../status";
import { canMutate } from "../roles";
import { useT } from "../i18n";

const DEFAULT_RUBRIC: Rubric = {
  id: "backend-v1",
  name: "Backend Engineer",
  dimensions: [
    { key: "skills", label: "Technical skills", weight_bp: 6000 },
    { key: "impact", label: "Impact and ownership", weight_bp: 4000 },
  ],
  merit_floor_bp: 6000,
  sigma_limit_bp: 500,
};

const RUBRIC_PRESETS: Rubric[] = [
  DEFAULT_RUBRIC,
  {
    id: "finance-v1",
    name: "Finance Staff",
    dimensions: [
      { key: "skills", label: "Accounting skills", weight_bp: 4000 },
      { key: "experience", label: "Experience", weight_bp: 3000 },
      { key: "communication", label: "Communication", weight_bp: 3000 },
    ],
    merit_floor_bp: 6000,
    sigma_limit_bp: 500,
  },
  {
    id: "general-v1",
    name: "General Staff",
    dimensions: [
      { key: "experience", label: "Experience", weight_bp: 3500 },
      { key: "skills", label: "Role skills", weight_bp: 3500 },
      { key: "communication", label: "Communication", weight_bp: 3000 },
    ],
    merit_floor_bp: 6000,
    sigma_limit_bp: 500,
  },
];

function useJobRubric(jobId: string | null) {
  const query = useQuery({
    queryKey: ["job-rubric", jobId],
    queryFn: () => command<Rubric | null>("job_rubric", { job_id: jobId }),
    enabled: Boolean(jobId),
  });
  // `data === null` means the backend found no saved rubric (the
  // standard rubric applies). `undefined` means loading or error:
  // rubric is null then, so no surface can display or submit a floor
  // that might not be this job's.
  return {
    rubric: (query.data === undefined ? null : (query.data ?? DEFAULT_RUBRIC)) as Rubric | null,
    hasSavedRubric: Boolean(query.data),
    isCustom: Boolean(query.data),
    isLoading: query.isLoading,
    isError: query.isError,
    error: query.error,
    refetch: query.refetch,
  };
}

function stageTone(stage: Application["stage"]): "neutral" | "ok" | "warn" | "bad" | "info" {
  if (stage === "offer" || stage === "hired") return "ok";
  if (stage === "rejected" || stage === "withdrawn") return "bad";
  if (stage === "review" || stage === "interview") return "info";
  return "neutral";
}

export function Hire({ session, focusId }: { session: SessionView; focusId?: string }) {
  const readOnly = !canMutate(session.role);
  const t = useT();
  const toast = useToast();
  const statusLabel = useStatusLabel();
  const queryClient = useQueryClient();
  const [selectedApplication, setSelectedApplication] = usePersistedState<string | null>("hire:selected", null);
  const [importOpen, setImportOpen] = useState(false);
  const [batchOpen, setBatchOpen] = useState(false);
  const [rejectOpen, setRejectOpen] = useState(false);
  const [withdrawOpen, setWithdrawOpen] = useState(false);
  const [extractOpen, setExtractOpen] = useState(false);
  const [compareIds, setCompareIds] = useState<string[]>([]);
  const [jobFilter, setJobFilter] = usePersistedState("hire:job", "");
  const [textFilter, setTextFilter] = usePersistedState("hire:text", "");
  const [stageFilter, setStageFilter] = usePersistedState("hire:stage", "");
  const [sortMode, setSortMode] = usePersistedState("hire:sort", "newest");
  const [scheduleSignal, setScheduleSignal] = useState(0);
  const [messageSignal, setMessageSignal] = useState(0);
  const [jobOpen, setJobOpen] = useState(false);
  const [jobTitle, setJobTitle] = useState("");
  const [jobUnit, setJobUnit] = useState("Company");
  const [jobLocation, setJobLocation] = useState("Jakarta");
  const [jobEmploymentType, setJobEmploymentType] = useState("full_time");
  const [jobOpenings, setJobOpenings] = useState("1");
  const [requisitionNo, setRequisitionNo] = useState("");
  const [jobExpiresOn, setJobExpiresOn] = useState("");
  const [requestedBy, setRequestedBy] = useState("");
  const [justification, setJustification] = useState("");
  const [jobDescription, setJobDescription] = useState("");
  const [postingChannels, setPostingChannels] = useState<string[]>([]);
  const [fadMinGpa, setFadMinGpa] = useState("");
  const [fadMajors, setFadMajors] = useState("");
  const [fadMinExperience, setFadMinExperience] = useState("");
  const [fadMinAccreditation, setFadMinAccreditation] = useState("");
  const [decideJob, setDecideJob] = useState<{ job: Job; approve: boolean } | null>(null);
  const [webBusy, setWebBusy] = useState(false);
  const [stageBusy, setStageBusy] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const jobs = useQuery({ queryKey: ["jobs"], queryFn: () => command<Job[]>("list_jobs") });
  // Server-paged pipeline: job/stage/text filters and sorting happen in
  // SQL; the renderer only ever holds one page of applications.
  const PAGE_SIZE = 25;
  const [page, setPage] = useState(0);
  const deferredText = useDeferredValue(textFilter);
  useEffect(() => {
    setPage(0);
  }, [jobFilter, stageFilter, deferredText, sortMode]);
  const applications = useQuery({
    queryKey: ["applications", jobFilter, stageFilter, deferredText, sortMode, page],
    queryFn: () =>
      command<Page<Application>>("list_applications_page", {
        job_id: jobFilter || null,
        stage: stageFilter || null,
        query: deferredText.trim() || null,
        sort: sortMode,
        limit: PAGE_SIZE,
        offset: page * PAGE_SIZE,
      }),
    placeholderData: keepPreviousData,
  });
  const pipeline = applications.data?.items ?? [];
  const totalApplications = applications.data?.total ?? 0;
  const pageCount = Math.max(1, Math.ceil(totalApplications / PAGE_SIZE));
  useEffect(() => {
    if (page > pageCount - 1) setPage(pageCount - 1);
  }, [page, pageCount]);

  const listRef = useRef<HTMLDivElement>(null);
  const jobById = useMemo(
    () => new Map((jobs.data ?? []).map((item) => [item.id, item])),
    [jobs.data],
  );
  const rowVirtualizer = useVirtualizer({
    count: pipeline.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => 64,
    overscan: 8,
  });

  // Deep-link focus: the target may live outside the current page, so
  // resolve it by id (application first, then the candidate's applications).
  const focusApplication = useQuery({
    queryKey: ["focus-application", focusId],
    queryFn: () => command<Application>("application", { application_id: focusId }),
    enabled: Boolean(
      focusId && !pipeline.some((a) => a.id === focusId || a.candidate_id === focusId),
    ),
  });
  const focusCandidateApps = useQuery({
    queryKey: ["focus-candidate-apps", focusId],
    queryFn: () => command<Application[]>("applications_for_candidate", { candidate_id: focusId }),
    enabled: Boolean(focusId && focusApplication.isError),
  });
  const focusTarget =
    pipeline.find((a) => a.id === focusId || a.candidate_id === focusId) ??
    focusApplication.data ??
    focusCandidateApps.data?.[0] ??
    null;

  const activeApplication = useMemo(() => {
    return pipeline.find((application) => application.id === selectedApplication) ?? focusTarget ?? pipeline[0] ?? null;
  }, [pipeline, selectedApplication, focusTarget]);

  useEffect(() => {
    if (focusTarget) setSelectedApplication(focusTarget.id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusTarget?.id]);

  const activeJob = useMemo(
    () => (jobs.data ?? []).find((j) => j.id === activeApplication?.job_id) ?? (jobs.data ?? [])[0] ?? null,
    [jobs.data, activeApplication],
  );
  const activeRubricQuery = useJobRubric(activeJob?.id ?? null);
  const { rubric: activeRubric } = activeRubricQuery;

  const candidateQuery = useQuery({
    queryKey: ["candidates", activeApplication?.candidate_id],
    queryFn: () => command<Candidate>("candidate", { candidate_id: activeApplication!.candidate_id }),
    enabled: Boolean(activeApplication?.candidate_id),
  });
  const candidate = candidateQuery.data ?? null;

  const evaluation = useQuery({
    queryKey: ["evaluation", activeApplication?.id],
    queryFn: () => command<Evaluation | null>("evaluation_for", { application_id: activeApplication?.id }),
    enabled: Boolean(activeApplication),
  });

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["applications"] }),
      queryClient.invalidateQueries({ queryKey: ["candidates"] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
      queryClient.invalidateQueries({ queryKey: ["approvals"] }),
      queryClient.invalidateQueries({ queryKey: ["evaluation"] }),
    ]);
  }


  async function advanceStage(stage: string) {
    if (readOnly) return;
    if (!activeApplication || stage === activeApplication.stage) return;
    setStageBusy(true);
    setError(null);
    try {
      await command("advance_application", {
        application_id: activeApplication.id,
        stage,
      });
      await refresh();
    } catch (caught) {
      setError(
        errorMessage(caught),
      );
    } finally {
      setStageBusy(false);
    }
  }

  function fadSummary(job: Job): string | null {
    const parts: string[] = [];
    if (job.fad_min_gpa_centi != null) {
      parts.push(t("hire_fad_summary_gpa", { gpa: (job.fad_min_gpa_centi / 100).toFixed(2) }));
    }
    if (job.fad_required_majors?.length) {
      parts.push(t("hire_fad_summary_majors", { majors: job.fad_required_majors.join(", ") }));
    }
    if (job.fad_min_experience_months != null) {
      parts.push(t("hire_fad_summary_experience", { months: job.fad_min_experience_months }));
    }
    if (job.fad_min_accreditation) {
      parts.push(t("hire_fad_summary_accreditation", { acc: job.fad_min_accreditation }));
    }
    return parts.length > 0 ? parts.join(" · ") : null;
  }

  async function exportWebJobs() {
    if (readOnly) return;
    setWebBusy(true);
    setError(null);
    try {
      const path = await command<string | null>("pick_save_file", {
        default_name: "career-jobs.json",
        filter_name: t("hire_export_web_jobs"),
        extension: "json",
      });
      if (!path) return;
      const bytes = await command<number>("export_career_jobs", { path });
      toast.ok(t("hire_export_done", { bytes }));
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setWebBusy(false);
    }
  }

  async function importWebApplications() {
    if (readOnly) return;
    setWebBusy(true);
    setError(null);
    try {
      const path = await command<string | null>("pick_open_file", {
        filter_name: t("hire_import_web"),
        extension: "json",
      });
      if (!path) return;
      const outcome = await command<WebImportOutcome>("import_web_applications", { path });
      toast.ok(
        t("hire_web_import_done", {
          imported: outcome.imported,
          skipped: outcome.skipped,
          assessments: outcome.assessments,
        }),
      );
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["jobs"] }),
        queryClient.invalidateQueries({ queryKey: ["today"] }),
      ]);
      await refresh();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setWebBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_hire")}</h1>
          <p>{t("hire_subtitle")}</p>
        </div>
        <div className="page-actions">
          <button className="btn" onClick={() => setJobOpen(true)} disabled={readOnly} title={readOnly ? t("role_readonly_note") : undefined}>
            <Briefcase size={15} /> {t("hire_new_job")}
          </button>
          <button className="btn primary" onClick={() => setImportOpen(true)} disabled={readOnly || (jobs.data ?? []).length === 0}>
            <Upload size={15} /> {t("hire_import_cv")}
          </button>
          <button className="btn" onClick={() => setBatchOpen(true)} disabled={readOnly || (jobs.data ?? []).length === 0}>
            {t("hire_batch_intake")}
          </button>
          <button className="btn" onClick={() => void exportWebJobs()} disabled={readOnly || webBusy} title={readOnly ? t("role_readonly_note") : undefined}>
            <Download size={15} /> {t("hire_export_web_jobs")}
          </button>
          <button className="btn" onClick={() => void importWebApplications()} disabled={readOnly || webBusy} title={readOnly ? t("role_readonly_note") : undefined}>
            <Upload size={15} /> {t("hire_import_web")}
          </button>
        </div>
      </div>

      {error ? <ErrorBox>{error}</ErrorBox> : null}
      {jobs.isError ? (
        <ErrorBox>
          {errorMessage(jobs.error)}{" "}
          <button className="btn sm" type="button" onClick={() => void jobs.refetch()}>
            {t("retry")}
          </button>
        </ErrorBox>
      ) : null}

      <div className="split">
        <section className="card" style={{ overflow: "hidden" }}>
          <div className="card-head">
            <h2>{t("hire_pipeline")}</h2>
            <span className="sub">{t("hire_showing_count", { shown: pipeline.length, total: totalApplications })}</span>
          </div>
          <div className="hire-filters">
            <div className="hire-filter-search">
              <input
                type="search"
                value={textFilter}
                onChange={(event) => setTextFilter(event.target.value)}
                placeholder={t("hire_search_placeholder")}
                aria-label={t("hire_search_aria")}
              />
            </div>
            <div className="hire-filter-row">
              <select
                value={stageFilter}
                onChange={(event) => setStageFilter(event.target.value)}
                aria-label={t("hire_filter_stage")}
              >
                <option value="">{t("hire_filter_all_stages")}</option>
                {["imported", "screening", "review", "interview", "offer", "hired", "rejected", "withdrawn"].map((stage) => (
                  <option key={stage} value={stage}>{statusLabel(stage)}</option>
                ))}
              </select>
              <select
                value={sortMode}
                onChange={(event) => setSortMode(event.target.value)}
                aria-label={t("hire_sort_label")}
              >
                <option value="newest">{t("hire_sort_newest")}</option>
                <option value="oldest">{t("hire_sort_oldest")}</option>
                <option value="name">{t("hire_sort_name")}</option>
                <option value="stage">{t("hire_sort_stage")}</option>
              </select>
              {textFilter || stageFilter || jobFilter ? (
                <button
                  className="btn ghost sm"
                  type="button"
                  onClick={() => { setTextFilter(""); setStageFilter(""); setJobFilter(""); }}
                >
                  {t("hire_filter_clear")}
                </button>
              ) : null}
            </div>
          </div>
          <div className="scroll-list" ref={listRef} style={{ maxHeight: 520, overflow: "auto" }}>
            <QueryState
              isLoading={applications.isLoading}
              isError={applications.isError}
              error={applications.error}
              onRetry={() => { void applications.refetch(); }}
              empty={pipeline.length === 0}
              emptyTitle={totalApplications === 0 && !jobFilter && !stageFilter && !deferredText.trim() ? t("hire_no_candidates") : t("hire_filter_nomatch")}
              emptyBody={totalApplications === 0 && !jobFilter && !stageFilter && !deferredText.trim() ? t("hire_no_candidates_body") : undefined}
            >
            {pipeline.length === 0 ? null : (
              <div style={{ height: `${rowVirtualizer.getTotalSize()}px`, position: "relative" }}>
                {rowVirtualizer.getVirtualItems().map((virtual) => {
                  const application = pipeline[virtual.index];
                  if (!application) return null;
                  const personName = application.candidate_name ?? null;
                  const job = jobById.get(application.job_id);
                  const checked = compareIds.includes(application.id);
                  return (
                    <div
                      key={application.id}
                      className="list-row"
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        transform: `translateY(${virtual.start}px)`,
                        borderBottom: "1px solid var(--line)",
                        background: activeApplication?.id === application.id ? "var(--surface-muted)" : "var(--surface)",
                      }}
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => setCompareIds((cur) => checked ? cur.filter((id) => id !== application.id) : [...cur.slice(-2), application.id])}
                        aria-label={t("hire_compare_aria", { name: personName ?? t("compliance_candidate") })}
                        title={t("hire_compare_title")}
                      />
                      <button
                        className="grow"
                        style={{ border: 0, background: "transparent", textAlign: "left", cursor: "pointer", display: "flex", gap: 8, alignItems: "center", flex: 1 }}
                        onClick={() => setSelectedApplication(application.id)}
                      >
                        <span className="icon-box">
                          <span style={{ fontWeight: 700, fontSize: 12 }}>{personName?.slice(0, 1) ?? "?"}</span>
                        </span>
                        <span className="grow">
                          <span className="title" style={{ display: "block" }}>{personName ?? t("hire_unknown_candidate")}</span>
                          <span className="meta" style={{ display: "block" }}>{job?.title ?? "—"}</span>
                        </span>
                        <StatusPill tone={stageTone(application.stage)} label={application.stage} />
                      </button>
                    </div>
                  );
                })}
              </div>
            )}
            </QueryState>
          </div>
          {pageCount > 1 ? (
            <div className="row" style={{ gap: 8, alignItems: "center", padding: "8px 14px", borderTop: "1px solid var(--line)" }}>
              <button className="btn sm" type="button" disabled={page <= 0} onClick={() => setPage((p) => Math.max(0, p - 1))}>
                {t("hire_prev_page")}
              </button>
              <span className="small faint">{t("hire_page_of", { page: page + 1, total: pageCount })}</span>
              <button className="btn sm" type="button" disabled={page >= pageCount - 1} onClick={() => setPage((p) => Math.min(pageCount - 1, p + 1))}>
                {t("hire_next_page")}
              </button>
            </div>
          ) : null}
          <div className="hire-jobs-panel">
            <div className="hire-jobs-head">
              <span className="small faint" style={{ fontWeight: 600, letterSpacing: "0.04em", textTransform: "uppercase" }}>
                {t("hire_open_jobs")}
              </span>
            </div>
            <div className="hire-job-pills">
              <button
                className={`btn sm ${jobFilter ? "" : "primary"}`}
                type="button"
                onClick={() => setJobFilter("")}
              >
                {t("hire_all_jobs")}
              </button>
              {(jobs.data ?? []).map((job) => (
                <button
                  className={`btn sm ${jobFilter === job.id ? "primary" : ""}`}
                  key={job.id}
                  type="button"
                  onClick={() => setJobFilter(job.id)}
                >
                  {job.title}
                </button>
              ))}
            </div>
            {(jobs.data ?? [])
              .filter((job) => job.status === "draft")
              .map((job) => {
                const summary = fadSummary(job);
                return (
                  <div key={job.id} className="hire-requisition-row">
                    <div className="grow" style={{ minWidth: 0 }}>
                      <div className="row" style={{ gap: 6, alignItems: "center", flexWrap: "wrap" }}>
                        <StatusPill tone="info" label={t("hire_fppk_badge")} />
                        <span className="small" style={{ fontWeight: 600 }}>
                          {job.requisition_no ? t("hire_fppk_no", { no: job.requisition_no }) : job.title}
                        </span>
                        {job.requisition_no ? <span className="small faint">{job.title}</span> : null}
                      </div>
                      {summary ? <div className="small faint" style={{ marginTop: 3 }}>{summary}</div> : null}
                    </div>
                    <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                      <button
                        className="btn sm primary"
                        type="button"
                        disabled={readOnly}
                        title={readOnly ? t("role_readonly_note") : undefined}
                        onClick={() => setDecideJob({ job, approve: true })}
                      >
                        {t("hire_approve_publish")}
                      </button>
                      <button
                        className="btn sm danger"
                        type="button"
                        disabled={readOnly}
                        title={readOnly ? t("role_readonly_note") : undefined}
                        onClick={() => setDecideJob({ job, approve: false })}
                      >
                        {t("common_reject")}
                      </button>
                    </div>
                  </div>
                );
              })}
            {activeJob ? (
              <div className="hire-job-meta">
                <div className="hire-job-meta-row">
                  <div className="grow small" style={{ minWidth: 0 }}>
                    {activeRubricQuery.isLoading ? (
                      <span className="faint">{t("common_loading")}</span>
                    ) : activeRubricQuery.isError ? (
                      <span className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                        <span style={{ color: "var(--danger)" }}>{errorMessage(activeRubricQuery.error)}</span>
                        <button className="btn ghost sm" type="button" onClick={() => void activeRubricQuery.refetch()}>
                          {t("retry")}
                        </button>
                      </span>
                    ) : activeRubricQuery.hasSavedRubric && activeRubric ? (
                      <span className="faint">{t("hire_rubric_summary", { name: activeRubric.name, floor: (activeRubric.merit_floor_bp / 100).toFixed(0) })}</span>
                    ) : (
                      <span className="faint">{t("hire_rubric_none")}</span>
                    )}
                    {fadSummary(activeJob) ? (
                      <div className="faint" style={{ marginTop: 3 }}>{fadSummary(activeJob)}</div>
                    ) : null}
                  </div>
                  <div className="row" style={{ gap: 8, flexWrap: "wrap", justifyContent: "flex-end" }}>
                    <RubricEditor readOnly={readOnly} job={activeJob} onSaved={async () => { await queryClient.invalidateQueries({ queryKey: ["job-rubric"] }); }} />
                    {activeJob.status !== "draft" ? (
                      <label className="hire-status-field">
                        {t("hire_job_status_label")}
                        <select
                          value={activeJob.status}
                          aria-label={t("hire_job_status_label")}
                          disabled={busy || readOnly}
                          onChange={async (event) => {
                            const status = event.target.value;
                            setBusy(true);
                            setError(null);
                            try {
                              await command("set_job_status", { job_id: activeJob.id, status });
                              await queryClient.invalidateQueries({ queryKey: ["jobs"] });
                            } catch (caught) {
                              setError(errorMessage(caught));
                            } finally {
                              setBusy(false);
                            }
                          }}
                        >
                          {(["open", "paused", "closed"] as const).map((status) => (
                            <option key={status} value={status}>{statusLabel(status)}</option>
                          ))}
                        </select>
                      </label>
                    ) : null}
                  </div>
                </div>
              </div>
            ) : null}
            {compareIds.length >= 2 ? <ComparePanel applicationIds={compareIds} onClear={() => setCompareIds([])} /> : null}
          </div>
        </section>

        <section className="card">
          {candidate && activeApplication ? (
            <>
              <div className="card-pad" style={{ borderBottom: "1px solid var(--line)" }}>
                <div className="row" style={{ alignItems: "flex-start" }}>
                  <div>
                    <div className="row" style={{ gap: 8 }}>
                      <h2 style={{ margin: 0, fontSize: 20, letterSpacing: "-0.03em" }}>{candidate.full_name}</h2>
                      <StatusPill
                        tone={candidate.consent === "granted" ? "ok" : candidate.consent === "withdrawn" ? "bad" : "warn"}
                        label={t("hire_consent_status", { status: candidate.consent })}
                      />
                    </div>
                    <div className="muted" style={{ marginTop: 3 }}>{candidate.headline ?? t("hire_candidate_fallback")}</div>
                    <div className="row small muted" style={{ gap: 14, marginTop: 9, flexWrap: "wrap" }}>
                      {candidate.email ? <span className="row" style={{ gap: 5 }}><Mail size={12} />{candidate.email}</span> : null}
                      {candidate.location ? <span className="row" style={{ gap: 5 }}><MapPin size={12} />{candidate.location}</span> : null}
                      <span>{t("hire_applied", { date: formatDate(activeApplication.created_at) })}</span>
                    </div>
                  </div>
                  <div style={{ marginLeft: "auto", textAlign: "right" }}>
                    <div className="faint small">{t("hire_application")}</div>
                    <div className="mono">{shortRef(activeApplication.id, "A")}</div>
                    <select
                      aria-label={t("hire_application_stage")}
                      value={activeApplication.stage}
                      disabled={stageBusy || activeApplication.stage === "hired" || activeApplication.stage === "rejected" || activeApplication.stage === "withdrawn"}
                      onChange={(event) => void advanceStage(event.target.value)}
                      style={{ marginTop: 8, display: "block", width: "100%" }}
                    >
                      {(() => {
                        const stages = ["imported", "screening", "review", "interview", "offer"];
                        const index = stages.indexOf(activeApplication.stage);
                        const options = index >= 0 ? stages.slice(index, index + 2) : [activeApplication.stage];
                        return options.map((stage) => (
                          <option key={stage} value={stage}>{statusLabel(stage)}</option>
                        ));
                      })()}
                    </select>
                    <button className="btn sm" style={{ marginTop: 8 }} onClick={() => setExtractOpen(true)} disabled={busy || readOnly || !activeRubric}>
                      <Sparkles size={13} /> {evaluation.data ? t("hire_reextract") : t("hire_extract")}
                    </button>
                  </div>
                </div>
              </div>

              <div className="card-pad">
                {evaluation.data ? (
                  <>
                    <EvaluationPanel
                      evaluation={evaluation.data}
                      meritFloorBp={activeRubric?.merit_floor_bp ?? null}
                    />
                    <InterviewKit evaluation={evaluation.data} />
                  </>
                ) : (
                  <div className="notice" style={{ marginBottom: 14 }}>
                    <Sparkles size={15} />
                    <div>
                      {t("hire_no_evaluation")}
                    </div>
                  </div>
                )}

                <div className="row" style={{ marginTop: 18, gap: 8 }}>
                  <button
                    className="btn danger"
                    onClick={() => setRejectOpen(true)}
                    disabled={readOnly || activeApplication.stage === "rejected" || candidate.consent !== "granted"}
                  >
                    <ShieldAlert size={15} /> {t("hire_reject")}
                  </button>
                  {activeApplication.stage !== "rejected" && activeApplication.stage !== "hired" && activeApplication.stage !== "withdrawn" ? (
                    <button
                      className="btn"
                      onClick={() => setWithdrawOpen(true)}
                      disabled={readOnly}
                      title={readOnly ? t("role_readonly_note") : undefined}
                    >
                      {t("hire_withdraw")}
                    </button>
                  ) : null}
                  <button className="btn" onClick={() => { setScheduleSignal((value) => value + 1); document.getElementById("hire-schedule")?.scrollIntoView({ behavior: "smooth" }); }}>
                    {t("hire_schedule")}
                  </button>
                  <button className="btn" onClick={() => { setMessageSignal((value) => value + 1); document.getElementById("hire-messages")?.scrollIntoView({ behavior: "smooth" }); }}>
                    {t("hire_draft_message")}
                  </button>
                  <span className="small faint" style={{ marginLeft: "auto" }}>
                    {t("hire_reject_reauth")}
                  </span>
                </div>
              </div>

              <div className="card-pad grid" style={{ borderTop: "1px solid var(--line)", gap: 18 }}>
                <div className="row" style={{ gap: 18, alignItems: "flex-start", flexWrap: "wrap" }}>
                  <RecommendationSection application={activeApplication} />
                  <TalentPoolControl application={activeApplication} readOnly={readOnly} onError={setError} />
                </div>
                <FadSection application={activeApplication} readOnly={readOnly} onError={setError} />
                <DckSection application={activeApplication} readOnly={readOnly} />
                <PsikotesSection application={activeApplication} readOnly={readOnly} onError={setError} />
                <CandidatePacketSection application={activeApplication} readOnly={readOnly} />
                <PendingApprovalsSection application={activeApplication} readOnly={readOnly} onError={setError} />
                <FinalReviewSection application={activeApplication} readOnly={readOnly} onError={setError} />
              </div>

              <div className="card-head" style={{ borderTop: "1px solid var(--line)" }}>
                <h3>{t("hire_consent_provenance")}</h3>
              </div>
              <div className="card-pad detail-grid">
                <Fact k={t("common_source")} v={candidate.source} />
                <div className="fact">
                  <div className="k">{t("hire_consent")}</div>
                  <div className="v"><ConsentLine readOnly={readOnly} candidateId={candidate.id} consent={candidate.consent} onChanged={refresh} /></div>
                </div>
                <Fact k={t("hire_candidate_ref")} v={shortRef(candidate.id, "C")} />
                <Fact k={t("nav_documents")} v={t("hire_documents_count", { count: candidate.document_ids.length })} />
              </div>
              <div className="card-pad grid" id="hire-schedule" style={{ borderTop: "1px solid var(--line)", gap: 18 }}>
                <ScheduleSection readOnly={readOnly} application={activeApplication} onError={setError} openSignal={scheduleSignal} />
                <InterviewSection session={session} application={activeApplication} onError={setError} />
                <OfferSection readOnly={readOnly} application={activeApplication} jobTitle={(jobs.data ?? []).find((job) => job.id === activeApplication.job_id)?.title ?? "Role"} jobMeta={(() => { const job = (jobs.data ?? []).find((item) => item.id === activeApplication.job_id); return job ? `${job.org_unit} · ${job.employment_type}` : ""; })()} onError={setError} />
                <JobBoardExportSection readOnly={readOnly} />
              </div>
              <div className="card-pad grid" id="hire-messages" style={{ borderTop: "1px solid var(--line)", gap: 18 }}>
                <MessageSection readOnly={readOnly} application={activeApplication} candidate={candidate} onError={setError} openSignal={messageSignal} />
                <FeedbackSection readOnly={readOnly} application={activeApplication} onError={setError} />
              </div>
              <div className="card-pad" style={{ borderTop: "1px solid var(--line)" }}>
                <DocumentVault
                  ownerType="candidate"
                  ownerId={candidate.id}
                  ownerLabel={candidate.full_name}
                  onError={setError}
                />
              </div>
            </>
          ) : (
            <div className="empty" style={{ padding: "70px 24px" }}>
              <div className="icon"><FileSearch size={18} /></div>
              <div style={{ fontWeight: 600, color: "var(--ink)" }}>{t("hire_open_case")}</div>
              <div className="small" style={{ marginTop: 4 }}>
                {t("hire_open_case_body")}
              </div>
            </div>
          )}
        </section>
      </div>

      {jobOpen ? (
        <Modal
          title={t("hire_create_job_title")}
          subtitle={t("hire_create_job_subtitle")}
          onClose={() => setJobOpen(false)}
          footer={
            <>
              <button className="btn" type="button" onClick={() => setJobOpen(false)}>{t("cancel")}</button>
              <button
                className="btn primary"
                form="job-form"
                type="submit"
                disabled={busy || !jobTitle.trim()}
              >
                {busy ? t("hire_creating") : t("hire_create_job")}
              </button>
            </>
          }
        >
          <form
            id="job-form"
            className="grid"
            style={{ gap: 10 }}
            onSubmit={async (event) => {
              event.preventDefault();
              setBusy(true);
              setError(null);
              try {
                const input: JobRequisitionInput = {
                  title: jobTitle.trim(),
                  org_unit: jobUnit.trim() || "Company",
                  location: jobLocation.trim(),
                  employment_type: jobEmploymentType,
                  openings: Math.max(1, Number(jobOpenings) || 1),
                  description: jobDescription.trim() || null,
                  requisition_no: requisitionNo.trim() || null,
                  requested_by: requestedBy.trim() || null,
                  justification: justification.trim() || null,
                  posting_channels: postingChannels,
                  fad_required_majors: fadMajors
                    .split(",")
                    .map((item) => item.trim())
                    .filter(Boolean),
                  fad_min_gpa_centi:
                    fadMinGpa.trim() === "" ? null : Math.round(Number(fadMinGpa) * 100),
                  fad_min_experience_months:
                    fadMinExperience.trim() === "" ? null : Math.round(Number(fadMinExperience)),
                  fad_min_accreditation: fadMinAccreditation || null,
                  expires_on: jobExpiresOn || null,
                };
                await command("create_job_requisition", { input });
                setJobOpen(false);
                setJobTitle("");
                setRequisitionNo("");
                setRequestedBy("");
                setJustification("");
                setJobDescription("");
                setPostingChannels([]);
                setFadMinGpa("");
                setFadMajors("");
                setFadMinExperience("");
                setFadMinAccreditation("");
                setJobExpiresOn("");
                toast.ok(t("hire_requisition_created"));
                await queryClient.invalidateQueries({ queryKey: ["jobs"] });
              } catch (caught) {
                setError(
                  errorMessage(caught),
                );
              } finally {
                setBusy(false);
              }
            }}
          >
            <Field label={t("hire_job_title")}>
              <input value={jobTitle} onChange={(event) => setJobTitle(event.target.value)} required autoFocus />
            </Field>
            <Field label={t("hire_org_unit")}>
              <input value={jobUnit} onChange={(event) => setJobUnit(event.target.value)} />
            </Field>
            <Field label={t("hire_job_location")}>
              <input value={jobLocation} onChange={(event) => setJobLocation(event.target.value)} required />
            </Field>
            <Field label={t("hire_job_employment_type")}>
              <select value={jobEmploymentType} onChange={(event) => setJobEmploymentType(event.target.value)}>
                <option value="full_time">{t("hire_emp_full_time")}</option>
                <option value="part_time">{t("hire_emp_part_time")}</option>
                <option value="contract">{t("hire_emp_contract")}</option>
                <option value="internship">{t("hire_emp_internship")}</option>
              </select>
            </Field>
            <Field label={t("hire_job_openings")}>
              <input type="number" min="1" step="1" value={jobOpenings} onChange={(event) => setJobOpenings(event.target.value)} required />
            </Field>
            <Field label={t("hire_job_expires_on")}>
              <input type="date" value={jobExpiresOn} onChange={(event) => setJobExpiresOn(event.target.value)} />
            </Field>
            <div style={{ fontWeight: 620, marginTop: 6 }}>{t("hire_fppk_section")}</div>
            <Field label={t("hire_req_no")}>
              <input
                value={requisitionNo}
                onChange={(event) => setRequisitionNo(event.target.value)}
                placeholder={t("hire_req_no_placeholder")}
              />
            </Field>
            <Field label={t("hire_requested_by")}>
              <input value={requestedBy} onChange={(event) => setRequestedBy(event.target.value)} />
            </Field>
            <Field label={t("hire_justification")}>
              <textarea value={justification} onChange={(event) => setJustification(event.target.value)} rows={3} />
            </Field>
            <Field label={t("hire_job_description")}>
              <textarea value={jobDescription} onChange={(event) => setJobDescription(event.target.value)} rows={3} />
            </Field>
            <Field label={t("hire_posting_channels")}>
              <span className="row" style={{ gap: 12, flexWrap: "wrap" }}>
                {(
                  [
                    ["web_career", t("hire_channel_web")],
                    ["jobstreet", t("hire_channel_jobstreet")],
                    ["linkedin", t("hire_channel_linkedin")],
                  ] as const
                ).map(([value, label]) => (
                  <label className="row small" key={value} style={{ gap: 6 }}>
                    <input
                      type="checkbox"
                      checked={postingChannels.includes(value)}
                      onChange={(event) =>
                        setPostingChannels((current) =>
                          event.target.checked
                            ? [...current, value]
                            : current.filter((item) => item !== value),
                        )
                      }
                    />
                    {label}
                  </label>
                ))}
              </span>
            </Field>
            <div style={{ fontWeight: 620, marginTop: 6 }}>{t("hire_fad_criteria")}</div>
            <Field label={t("hire_fad_min_gpa")}>
              <input
                type="number"
                min="0"
                max="4"
                step="0.01"
                value={fadMinGpa}
                onChange={(event) => setFadMinGpa(event.target.value)}
              />
            </Field>
            <Field label={t("hire_fad_majors")}>
              <input
                value={fadMajors}
                onChange={(event) => setFadMajors(event.target.value)}
                placeholder={t("hire_fad_majors_placeholder")}
              />
            </Field>
            <Field label={t("hire_fad_min_experience")}>
              <input
                type="number"
                min="0"
                step="1"
                value={fadMinExperience}
                onChange={(event) => setFadMinExperience(event.target.value)}
              />
            </Field>
            <Field label={t("hire_fad_min_accreditation")}>
              <select
                value={fadMinAccreditation}
                onChange={(event) => setFadMinAccreditation(event.target.value)}
              >
                <option value="">{t("common_not_set")}</option>
                <option value="C">C</option>
                <option value="B">B</option>
                <option value="A">A</option>
                <option value="Unggul">Unggul</option>
              </select>
            </Field>
          </form>
        </Modal>
      ) : null}

      {importOpen ? (
        <ImportDialog
          jobs={jobs.data ?? []}
          onClose={() => setImportOpen(false)}
          onImported={async (application) => {
            setImportOpen(false);
            setSelectedApplication(application.id);
            await refresh();
          }}
        />
      ) : null}

      {batchOpen ? (
        <BatchDialog
          jobs={jobs.data ?? []}
          onClose={() => setBatchOpen(false)}
          onDone={refresh}
        />
      ) : null}

      {extractOpen && activeApplication && activeRubric ? (
        <ExtractDialog
          applicationId={activeApplication.id}
          candidateId={candidate?.id ?? activeApplication.candidate_id}
          rubric={activeRubric}
          onClose={() => setExtractOpen(false)}
          onScored={async () => {
            setExtractOpen(false);
            await refresh();
          }}
        />
      ) : null}

      {rejectOpen && activeApplication && candidate ? (
        <RejectDialog
          candidate={candidate}
          applicationId={activeApplication.id}
          session={session}
          onClose={() => setRejectOpen(false)}
          onRejected={async () => {
            setRejectOpen(false);
            await refresh();
          }}
        />
      ) : null}

      {withdrawOpen && activeApplication ? (
        <ReasonDialog
          title={t("hire_withdraw_title", { name: candidate?.full_name ?? t("hire_candidate_fallback") })}
          body={t("hire_withdraw_body")}
          confirmLabel={t("hire_withdraw_confirm")}
          danger
          minLength={10}
          onClose={() => setWithdrawOpen(false)}
          onSubmit={async (reason) => {
            if (readOnly) return;
            try {
              await command("withdraw_application", { application_id: activeApplication.id, reason });
              setWithdrawOpen(false);
              await refresh();
            } catch (caught) {
              setError(errorMessage(caught));
              throw caught;
            }
          }}
        />
      ) : null}

      {decideJob ? (
        <ReasonDialog
          title={decideJob.approve ? t("hire_req_approve_title") : t("hire_req_reject_title")}
          body={decideJob.approve ? t("hire_req_approve_body") : t("hire_req_reject_body")}
          confirmLabel={decideJob.approve ? t("hire_approve_publish") : t("common_reject")}
          danger={!decideJob.approve}
          requirePassword
          minLength={10}
          onClose={() => setDecideJob(null)}
          onSubmit={async (note, password) => {
            if (readOnly) return;
            await command("reauth", { password });
            await command("decide_job_requisition", {
              job_id: decideJob.job.id,
              approve: decideJob.approve,
              note,
            });
            setDecideJob(null);
            toast.ok(t("ui_action_done"));
            await queryClient.invalidateQueries({ queryKey: ["jobs"] });
          }}
        />
      ) : null}
    </>
  );
}

function EvaluationPanel({
  evaluation,
  meritFloorBp,
}: {
  evaluation: Evaluation;
  meritFloorBp: number | null;
}) {
  const t = useT();
  const score = evaluation.overall_bp / 100;
  const floor = meritFloorBp === null ? null : meritFloorBp / 100;
  const sigma = evaluation.sigma_bp / 100;
  return (
    <div className="grid" style={{ gap: 14 }}>
      <div className="row" style={{ alignItems: "flex-end", gap: 16 }}>
        <div className="score">
          <span className="big">{score.toFixed(1)}</span>
          <span className="pct">%</span>
        </div>
        <div style={{ paddingBottom: 6 }}>
          {floor !== null ? (
            <StatusPill
              tone={score >= floor ? "ok" : "warn"}
              label={score >= floor ? t("hire_eval_above", { floor: floor.toFixed(0) }) : t("hire_eval_review", { floor: floor.toFixed(0) })}
            />
          ) : null}
          <div className="small muted" style={{ marginTop: 4 }}>
            {t("hire_sigma", { sigma: sigma.toFixed(1), count: evaluation.runs })}
          </div>
        </div>
        <div style={{ marginLeft: "auto", textAlign: "right" }} className="small muted">
          {t("hire_rubric_id", { id: evaluation.rubric_id })}
          <div className="mono faint">{evaluation.id.slice(0, 8)}</div>
        </div>
      </div>

      <div className="grid" style={{ gap: 10 }}>
        {Object.entries(evaluation.dimension_scores).map(([key, value]) => (
          <div key={key}>
            <div className="row small" style={{ justifyContent: "space-between", marginBottom: 4 }}>
              <span style={{ fontWeight: 600 }}>{key.replaceAll("_", " ")}</span>
              <span className="muted">{(value / 100).toFixed(1)}%</span>
            </div>
            <ScoreBar value={value} label={key.replaceAll("_", " ")} />
          </div>
        ))}
      </div>

      <div>
        <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
          <div style={{ fontWeight: 600 }}>{t("hire_evidence")}</div>
          <span className="pill">{t("hire_excerpts", { count: evaluation.evidence.length })}</span>
        </div>
        {evaluation.evidence.length === 0 ? (
          <div className="small muted">{t("hire_no_evidence")}</div>
        ) : (
          <div className="grid" style={{ gap: 8 }}>
            {evaluation.evidence.map((item) => (
              <blockquote
                key={`${item.dimension}-${item.quote}`}
                style={{
                  margin: 0,
                  borderLeft: "3px solid var(--line-strong)",
                  background: "var(--surface-muted)",
                  borderRadius: "0 8px 8px 0",
                  padding: "9px 12px",
                }}
              >
                <div className="small" style={{ color: "var(--ink-soft)", fontWeight: 600 }}>
                  {t("hire_evidence_meta", {
                    dimension: item.dimension,
                    page: item.page ?? "—",
                    confidence: (item.confidence_bp / 100).toFixed(0),
                  })}
                </div>
                <div style={{ marginTop: 3 }}>“{item.quote}”</div>
              </blockquote>
            ))}
          </div>
        )}
        {evaluation.flags.length > 0 ? (
          <div className="row small" style={{ marginTop: 8, gap: 6, color: "var(--warning)" }}>
            <ShieldAlert size={13} /> {t("hire_flags", { flags: evaluation.flags.join(", ") })}
          </div>
        ) : null}
      </div>
    </div>
  );
}

interface BatchOutcome {
  batch_id: string;
  imported: number;
  duplicates: number;
  failed: number;
  items: {
    filename: string;
    status: string;
    candidate_id?: string | null;
    application_id?: string | null;
    document_id?: string | null;
    error_detail?: string | null;
  }[];
}

interface BatchScoreOutcome {
  scored: number;
  skipped_no_consent: number;
  failed: number;
}

interface ImportBatchView {
  id: string;
  source: string;
  status: string;
  total_files: number;
  total_bytes: number;
  created_at: number;
  completed_at: number | null;
}

function BatchDialog({
  jobs,
  onClose,
  onDone,
}: {
  jobs: Job[];
  onClose: () => void;
  onDone: () => Promise<void>;
}) {
  const t = useT();
  const [jobId, setJobId] = useState(jobs[0]?.id ?? "");
  const [files, setFiles] = useState<File[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<BatchOutcome | null>(null);
  const [batchIds, setBatchIds] = useState<string[]>([]);
  const [scoreOutcome, setScoreOutcome] = useState<BatchScoreOutcome | null>(null);
  const [scoring, setScoring] = useState(false);
  const [progress, setProgress] = useState<{
    file: number;
    files: number;
    bytes: number;
    totalBytes: number;
  } | null>(null);
  const queryClient = useQueryClient();
  const pastBatches = useQuery({
    queryKey: ["import-batches"],
    queryFn: () => command<ImportBatchView[]>("list_import_batches"),
  });

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (files.length === 0 || !jobId) return;
    setBusy(true);
    setError(null);
    setOutcome(null);
    setBatchIds([]);
    setScoreOutcome(null);
    // The backend caps one import batch at 100 files; larger selections are
    // processed as sequential batches so nothing is silently discarded.
    const totalBytes = files.reduce((sum, file) => sum + file.size, 0);
    const aggregate: BatchOutcome = { batch_id: "", imported: 0, duplicates: 0, failed: 0, items: [] };
    const committed: string[] = [];
    let currentBatch: string | null = null;
    try {
      let completedBytes = 0;
      let completedFiles = 0;
      for (let start = 0; start < files.length; start += 100) {
        const group = files.slice(start, start + 100);
        currentBatch = await command<string>("begin_import_batch", {
          job_id: jobId,
          files: group.map((file) => ({
            filename: file.name,
            mime_type: file.type || "application/octet-stream",
            size_bytes: file.size,
          })),
        });
        for (let index = 0; index < group.length; index += 1) {
          const file = group[index];
          const buffer = new Uint8Array(await file.arrayBuffer());
          const chunkSize = 1024 * 1024;
          if (buffer.length === 0) {
            // Zero-byte files still need a terminal chunk or the batch
            // never finalises the item (the backend then waits forever
            // for `last` on commit).
            await command("stage_import_batch_chunk", {
              batch_id: currentBatch,
              position: index,
              offset: 0,
              chunk_base64: "",
              last: true,
            });
          }
          for (let offset = 0; offset < buffer.length; offset += chunkSize) {
            const end = Math.min(offset + chunkSize, buffer.length);
            const chunk = buffer.subarray(offset, end);
            await command("stage_import_batch_chunk", {
              batch_id: currentBatch,
              position: index,
              offset,
              chunk_base64: bytesToBase64(chunk),
              last: end >= buffer.length,
            });
            setProgress({
              file: completedFiles + index + 1,
              files: files.length,
              bytes: completedBytes + end,
              totalBytes,
            });
          }
          completedBytes += buffer.length;
        }
        const result = await command<BatchOutcome>("commit_import_batch", {
          batch_id: currentBatch,
        });
        committed.push(currentBatch);
        if (!aggregate.batch_id) aggregate.batch_id = currentBatch;
        aggregate.imported += result.imported;
        aggregate.duplicates += result.duplicates;
        aggregate.failed += result.failed;
        aggregate.items.push(...result.items);
        completedFiles += group.length;
        currentBatch = null;
      }
      setBatchIds(committed);
      setOutcome({ ...aggregate });
      await queryClient.invalidateQueries({ queryKey: ["import-batches"] });
      await onDone();
    } catch (caught) {
      if (currentBatch) {
        await command("cancel_import_batch", { batch_id: currentBatch }).catch(() => undefined);
      }
      setError(errorMessage(caught));
    } finally {
      setProgress(null);
      setBusy(false);
    }
  }

  async function scoreBatch() {
    if (batchIds.length === 0) return;
    setScoring(true);
    setError(null);
    try {
      const totals: BatchScoreOutcome = { scored: 0, skipped_no_consent: 0, failed: 0 };
      for (const batchId of batchIds) {
        await command<number>("grant_batch_consent", { batch_id: batchId });
        const scored = await command<BatchScoreOutcome>("score_import_batch", {
          batch_id: batchId,
        });
        totals.scored += scored.scored;
        totals.skipped_no_consent += scored.skipped_no_consent;
        totals.failed += scored.failed;
      }
      setScoreOutcome(totals);
      await onDone();
    } catch (caught) {
      setError(
        errorMessage(caught),
      );
    } finally {
      setScoring(false);
    }
  }

  return (
    <Modal
      title={t("hire_batch_title")}
      subtitle={t("hire_batch_subtitle")}
      onClose={() => {
        // Closing mid-upload would unmount while chunks still stream;
        // the outcome would be lost. Refuse until the batch settles.
        if (!busy && !scoring) onClose();
      }}
      wide
    >
      <form onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("common_job")}>
          <select value={jobId} onChange={(event) => setJobId(event.target.value)} required>
            {jobs.map((job) => <option key={job.id} value={job.id}>{job.title}</option>)}
          </select>
        </Field>
        <Field label={t("hire_cv_files")} hint={t("hire_cv_hint")}>
          <input
            type="file"
            multiple
            accept=".pdf,.docx,.txt"
            onChange={(event) => setFiles(Array.from(event.target.files ?? []))}
            required
          />
        </Field>
        <div className="small muted">{t("hire_files_selected", { count: files.length })}</div>
        {progress ? (
          <div className="small muted">
            {t("hire_uploading", {
              current: progress.file,
              total: progress.files,
              done: (progress.bytes / 1024 / 1024).toFixed(1),
              size: (progress.totalBytes / 1024 / 1024).toFixed(1),
            })}
          </div>
        ) : null}
        {outcome ? (
          <div className="notice">
            <CheckCircle2 size={15} />
            <div>
              {t("hire_imported_summary", { imported: outcome.imported, duplicates: outcome.duplicates, failed: outcome.failed })}
              {outcome.items.filter((item) => item.status !== "imported").map((item) => (
                <div key={item.filename} className="small" style={{ marginTop: 4 }}>
                  {item.filename}: {item.status}{item.error_detail ? ` — ${item.error_detail}` : ""}
                </div>
              ))}
              {outcome.imported > 0 ? (
                <button className="btn sm primary" type="button" disabled={scoring} onClick={scoreBatch} style={{ marginTop: 8 }}>
                  {scoring ? t("hire_scoring") : t("hire_grant_score", { count: outcome.imported })}
                </button>
              ) : null}
              {scoreOutcome ? (
                <div className="small" style={{ marginTop: 6 }}>
                  {t("hire_scored_summary", { scored: scoreOutcome.scored, skipped: scoreOutcome.skipped_no_consent, failed: scoreOutcome.failed })}
                </div>
              ) : null}
            </div>
          </div>
        ) : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {(pastBatches.data ?? []).length > 0 ? (
          <div className="small muted">
            <div>{t("hire_batch_history")}</div>
            <ul style={{ margin: "4px 0 0", paddingLeft: 18 }}>
              {[...(pastBatches.data ?? [])].reverse().slice(0, 6).map((batch) => (
                <li key={batch.id}>
                  {batch.source} · {batch.status} · {t("hire_files_selected", { count: batch.total_files })} ·{" "}
                  {formatDateTime(new Date(batch.created_at).toISOString())}
                </li>
              ))}
            </ul>
          </div>
        ) : null}
        <div className="row">
          <button className="btn" type="button" onClick={onClose} disabled={busy || scoring}>{t("close")}</button>
          <button className="btn primary" type="submit" disabled={busy || files.length === 0 || !jobId} style={{ marginLeft: "auto" }}>
            {busy ? t("hire_importing") : t("hire_import_n", { count: files.length })}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function Fact({ k, v }: { k: string; v: string }) {  return (
    <div className="fact">
      <div className="k">{k}</div>
      <div className="v">{v}</div>
    </div>
  );
}

function ImportDialog({
  jobs,
  onClose,
  onImported,
}: {
  jobs: Job[];
  onClose: () => void;
  onImported: (application: Application) => Promise<void>;
}) {
  const t = useT();
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [headline, setHeadline] = useState("");
  const [source, setSource] = useState("LinkedIn");
  const [jobId, setJobId] = useState(jobs[0]?.id ?? "");
  const [consent, setConsent] = useState<Candidate["consent"]>("pending");
  const [cvFile, setCvFile] = useState<File | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      // Attach the CV in the same step: re-uploading it later in the
      // Extract dialog was a dead-end import (candidate sat in the
      // pipeline document-less).
      let document: Record<string, unknown> | null = null;
      if (cvFile) {
        const buffer = new Uint8Array(await cvFile.arrayBuffer());
        let binary = "";
        const chunk = 8192;
        for (let i = 0; i < buffer.length; i += chunk) {
          binary += String.fromCharCode(...buffer.slice(i, i + chunk));
        }
        document = {
          filename: cvFile.name,
          mime_type: cvFile.type || "application/octet-stream",
          bytes: btoa(binary),
          expires_on: null,
          tags: ["cv"],
        };
      }
      const result = await command<[Candidate, Application]>("import_candidate", {
        input: {
          full_name: name,
          email: email || null,
          phone: null,
          source,
          headline: headline || null,
          job_id: jobId,
          consent,
          document,
        },
      });
      await onImported(result[1]);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("hire_import_title")}
      subtitle={t("hire_import_subtitle")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="import-form" type="submit" disabled={busy || !name || !jobId}>
            {busy ? t("hire_importing") : t("hire_import_and_open")}
            <ArrowRight size={15} />
          </button>
        </>
      }
    >
      <form id="import-form" onSubmit={submit} className="form-grid">
        <Field label={t("hire_full_name")}>
          <input value={name} onChange={(event) => setName(event.target.value)} required autoFocus />
        </Field>
        <Field label={t("people_email")}>
          <input type="email" value={email} onChange={(event) => setEmail(event.target.value)} />
        </Field>
        <Field label={t("hire_headline")}>
          <input value={headline} onChange={(event) => setHeadline(event.target.value)} placeholder={t("hire_headline_placeholder")} />
        </Field>
        <Field label={t("common_source")}>
          <select value={source} onChange={(event) => setSource(event.target.value)}>
            <option>LinkedIn</option>
            <option value="Referral">{t("hire_source_referral")}</option>
            <option value="Job board">{t("hire_source_job_board")}</option>
            <option value="Manual">{t("hire_source_manual")}</option>
          </select>
        </Field>
        <Field label={t("common_job")}>
          <select value={jobId} onChange={(event) => setJobId(event.target.value)} required>
            {jobs.map((job) => <option key={job.id} value={job.id}>{job.title}</option>)}
          </select>
        </Field>
        <Field label={t("hire_import_cv_label")} hint={t("hire_import_cv_hint")}>
          <input
            type="file"
            accept=".pdf,.txt,.docx,.doc,.rtf"
            onChange={(event) => {
              const file = event.target.files?.[0] ?? null;
              setCvFile(file);
              if (file && !name) {
                setName(file.name.replace(/\.[^.]+$/, "").replace(/[-_]+/g, " ").trim());
              }
            }}
          />
        </Field>
        <Field label={t("hire_consent")} hint={t("hire_consent_hint")}>
          <select value={consent} onChange={(event) => setConsent(event.target.value as Candidate["consent"])}>
            <option value="pending">{t("hire_consent_pending")}</option>
            <option value="granted">{t("hire_consent_granted")}</option>
            <option value="withdrawn">{t("hire_consent_withdrawn")}</option>
          </select>
        </Field>
        <div className="span-2">
          <div className="notice">
            <CheckCircle2 size={15} />
            <div>{t("hire_no_auto")}</div>
          </div>
        </div>
        {error ? <div className="span-2"><ErrorBox>{error}</ErrorBox></div> : null}
      </form>
    </Modal>
  );
}

function RejectDialog({
  candidate,
  applicationId,
  session,
  onClose,
  onRejected,
}: {
  candidate: Candidate;
  applicationId: string;
  session: SessionView;
  onClose: () => void;
  onRejected: () => Promise<void>;
}) {
  const t = useT();
  const [reason, setReason] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      const approval = await command<{ id: string } | null>("request_rejection_override", {
        application_id: applicationId,
        reason,
      });
      if (approval) {
        await command("decide_approval", {
          approval_id: approval.id,
          approve: true,
          note: `Rejection sign-off: ${reason}`,
        });
      }
      await command("reject_candidate", {
        application_id: applicationId,
        reason,
      });
      await onRejected();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("hire_reject_title", { name: candidate.full_name })}
      subtitle={t("hire_reject_subtitle")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn danger" form="reject-form" type="submit" disabled={busy || reason.trim().length < 10 || !password}>
            {busy ? t("hire_recording") : t("hire_record_rejection")}
          </button>
        </>
      }
    >
      <form id="reject-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <ShieldAlert size={15} />
          <div>
            {t("hire_reject_notice", { name: session.display_name })}
            <div style={{ marginTop: 4 }}>{t("hire_reject_signoff_rule")}</div>
          </div>
        </div>
        <Field label={t("common_reason")} hint={t("hire_reason_hint")}>
          <textarea value={reason} onChange={(event) => setReason(event.target.value)} autoFocus />
        </Field>
        <Field label={t("offboarding_confirm_password")}>
          <PasswordField value={password} onChange={setPassword} />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}



function ExtractDialog({
  applicationId,
  candidateId,
  rubric,
  onClose,
  onScored,
}: {
  applicationId: string;
  candidateId: string;
  rubric: Rubric;
  onClose: () => void;
  onScored: () => Promise<void>;
}) {
  const t = useT();
  const [text, setText] = useState("");
  const [fileName, setFileName] = useState<string | null>(null);
  const [fileBase64, setFileBase64] = useState<string | null>(null);
  const [fileMime, setFileMime] = useState("text/plain");
  const [useLive, setUseLive] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  async function onFile(file: File) {
    setError(null);
    let buffer: Uint8Array;
    try {
      buffer = new Uint8Array(await file.arrayBuffer());
    } catch (caught) {
      setError(errorMessage(caught));
      return;
    }
    let binary = "";
    const chunk = 8192;
    for (let i = 0; i < buffer.length; i += chunk) {
      binary += String.fromCharCode(...buffer.slice(i, i + chunk));
    }
    setFileName(file.name);
    setFileBase64(btoa(binary));
    setFileMime(file.type || "application/octet-stream");
    if (file.name.toLowerCase().endsWith(".txt") || file.type.startsWith("text/")) {
      try {
        setText(new TextDecoder().decode(buffer));
      } catch {
        /* keep pasted text */
      }
    } else {
      setText("");
    }
  }

  const isFile = Boolean(fileBase64 && /\.(pdf|docx)$/i.test(fileName ?? ""));

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    setNotice(null);
    let fellBack = false;
    try {
      const activeRubric = rubric;
      if (isFile) {
        const uploaded = await command<Document>("upload_document", {
          owner_type: "candidate",
          owner_id: candidateId,
          filename: fileName,
          mime_type: fileMime,
          base64: fileBase64,
          expires_on: null,
        });
        await command("extract_and_evaluate", {
          application_id: applicationId,
          document_id: uploaded.id,
          rubric: activeRubric,
        });
      } else if (useLive) {
        try {
          await command("extract_with_provider", {
            application_id: applicationId,
            document_text: text,
            rubric: activeRubric,
          });
        } catch (caught) {
          const msg = errorMessage(caught);
          // Fall back to offline so a missing key or quota never blocks hiring.
          if (msg.includes("OPENCODE_API_KEY") || msg.includes("provider") || msg.includes("key")) {
            fellBack = true;
            setNotice(t("hire_live_fallback", { error: msg.slice(0, 120) }));
            await command("evaluate_from_text", {
              application_id: applicationId,
              document_text: text,
              rubric: activeRubric,
            });
          } else {
            throw caught;
          }
        }
      } else {
        await command("evaluate_from_text", {
          application_id: applicationId,
          document_text: text,
          rubric: activeRubric,
        });
      }
      await onScored();
      // When the live model was unavailable and we scored offline instead,
      // keep the dialog open so the operator actually sees that notice.
      if (!fellBack) onClose();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("hire_extract_title")}
      subtitle={t("hire_extract_subtitle", { name: rubric.name })}
      onClose={onClose}
      wide
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button
            className="btn primary"
            form="extract-form"
            type="submit"
            disabled={busy || (!isFile && text.trim().length < 20)}
          >
            {busy ? t("hire_extracting") : t("hire_run_extraction")}
            <Sparkles size={15} />
          </button>
        </>
      }
    >
      <form id="extract-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="row">
          <input
            ref={fileRef}
            type="file"
            accept=".txt,.md,.pdf,.docx"
            style={{ display: "none" }}
            aria-label={t("hire_choose_cv_aria")}
            onChange={(event) => {
              const file = event.target.files?.[0];
              if (file) void onFile(file);
            }}
          />
          <button className="btn sm" type="button" onClick={() => fileRef.current?.click()}>
            <Upload size={13} /> {fileName ?? t("hire_choose_file")}
          </button>
          {fileName ? (
            <span className="small faint">
              {/\.(pdf|docx)$/i.test(fileName)
                ? t("hire_parsed_rust")
                : t("hire_read_text")}
            </span>
          ) : null}
        </div>
        {!isFile ? (
          <Field label={t("hire_cv_text")} hint={t("hire_cv_text_hint")}>
            <textarea value={text} onChange={(event) => setText(event.target.value)} style={{ minHeight: 160 }} placeholder={t("hire_extract_placeholder")} />
          </Field>
        ) : (
          <div className="notice">
            <Sparkles size={15} />
            <div>
              {t("hire_file_notice", { name: fileName ?? "" })}
            </div>
          </div>
        )}
        {!isFile ? (
          <label className="row small" style={{ gap: 8, alignItems: "flex-start" }}>
            <input type="checkbox" checked={useLive} onChange={(e) => setUseLive(e.target.checked)} style={{ marginTop: 3 }} />
            <span>
              {t("hire_live_model")}
            </span>
          </label>
        ) : null}
        {notice ? <div className="notice"><Sparkles size={13} /><div>{notice}</div></div> : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

export function RubricEditor({ job, onSaved, readOnly = false }: { job: Job; onSaved: () => Promise<void>; readOnly?: boolean }) {
  const t = useT();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [dimensions, setDimensions] = useState<{ key: string; label: string; weight_bp: number }[]>([]);
  const [merit, setMerit] = useState("60");
  const [sigma, setSigma] = useState("5");
  const [preset, setPreset] = useState("");
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function load() {
    setError(null);
    setLoading(true);
    setLoaded(false);
    try {
      const existing = await command<Rubric | null>("job_rubric", { job_id: job.id });
      const base = existing ?? DEFAULT_RUBRIC;
      setDimensions(base.dimensions.map((d) => ({ ...d })));
      setMerit(String(base.merit_floor_bp / 100));
      setSigma(String(base.sigma_limit_bp / 100));
      setLoaded(true);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setLoading(false);
    }
  }

  const total = dimensions.reduce((s, d) => s + (Number(d.weight_bp) || 0), 0);

  async function save() {
    if (readOnly) return;
    setBusy(true);
    setError(null);
    try {
      const rubric: Rubric = {
        id: `${job.title.toLowerCase().replaceAll(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "role"}-v1`,
        name: job.title,
        dimensions: dimensions.map((d) => ({ key: d.key.trim().toLowerCase().replaceAll(/\s+/g, "_"), label: d.label.trim(), weight_bp: Math.round(Number(d.weight_bp)) })),
        merit_floor_bp: Math.round(Number(merit) * 100),
        sigma_limit_bp: Math.round(Number(sigma) * 100),
      };
      await command("save_job_rubric", { job_id: job.id, rubric });
      await queryClient.invalidateQueries({ queryKey: ["job-rubric", job.id] });
      await onSaved();
      setOpen(false);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <button className="btn sm" onClick={() => { setOpen(true); void load(); }}>{t("hire_edit_rubric")}</button>
      {open ? (
        <Modal title={t("hire_rubric_title", { name: job.title })} subtitle={t("hire_rubric_subtitle")} onClose={() => setOpen(false)}
          footer={<><button className="btn" onClick={() => setOpen(false)}>{t("cancel")}</button><button className="btn primary" onClick={save} disabled={busy || loading || !loaded || total !== 10_000 || dimensions.length === 0}>{busy ? t("common_saving") : t("hire_save_percent", { percent: (total / 100).toFixed(0) })}</button></>}>
          {loading ? <div className="small faint">{t("common_loading")}</div> : null}
          <div className="grid" style={{ gap: 10, opacity: loading || !loaded ? 0.5 : 1, pointerEvents: loading || !loaded ? "none" : "auto" }}>
            <Field label={t("hire_preset")} hint={t("hire_preset_hint")}>
              <select value={preset} onChange={(e) => {
                setPreset(e.target.value);
                const found = RUBRIC_PRESETS.find((r) => r.id === e.target.value);
                if (found) {
                  setDimensions(found.dimensions.map((d) => ({ ...d })));
                  setMerit(String(found.merit_floor_bp / 100));
                  setSigma(String(found.sigma_limit_bp / 100));
                }
              }}>
                <option value="">{t("hire_custom")}</option>
                {RUBRIC_PRESETS.map((r) => <option key={r.id} value={r.id}>{r.name}</option>)}
              </select>
            </Field>
            {dimensions.map((d, i) => (
              <div className="row" key={i} style={{ gap: 6 }}>
                <input value={d.label} onChange={(e) => setDimensions((cur) => cur.map((x, j) => j === i ? { ...x, label: e.target.value, key: e.target.value.toLowerCase().replaceAll(/\s+/g, "_") } : x))} placeholder={t("hire_dimension_label_aria")} style={{ flex: 2 }} aria-label={t("hire_dimension_label_aria")} />
                <input type="number" value={Math.round(d.weight_bp / 100)} onChange={(e) => setDimensions((cur) => cur.map((x, j) => j === i ? { ...x, weight_bp: Number(e.target.value) * 100 } : x))} style={{ width: 70 }} aria-label={t("hire_weight_aria")} min={5} max={80} />
                <span className="small faint">%</span>
                <button className="btn sm" onClick={() => setDimensions((cur) => cur.filter((_, j) => j !== i))} disabled={dimensions.length <= 1}>{t("common_remove")}</button>
              </div>
            ))}
            <button className="btn sm" onClick={() => setDimensions((cur) => [...cur, { key: `dim_${cur.length + 1}`, label: t("hire_new_dimension"), weight_bp: 1000 }])}>{t("hire_add_dimension")}</button>
            <div className="row" style={{ gap: 8 }}>
              <Field label={t("hire_merit_floor")}><input type="number" value={merit} onChange={(e) => setMerit(e.target.value)} min={40} max={90} /></Field>
              <Field label={t("hire_sigma_limit")}><input type="number" value={sigma} onChange={(e) => setSigma(e.target.value)} min={1} max={20} /></Field>
            </div>
            {total !== 10_000 ? <ErrorBox>{t("hire_weights_sum", { total: (total / 100).toFixed(1) })}</ErrorBox> : null}
            {error ? <ErrorBox>{error}</ErrorBox> : null}
          </div>
        </Modal>
      ) : null}
    </>
  );
}

export function InterviewKit({ evaluation }: { evaluation: Evaluation }) {
  const t = useT();
  const questions: string[] = [];
  for (const [key, score] of Object.entries(evaluation.dimension_scores)) {
    const ev = evaluation.evidence.find((e) => e.dimension === key);
    if (!ev) {
      questions.push(t("hire_interview_q_missing", { dimension: key.replaceAll("_", " ") }));
    } else if (score < 6000) {
      questions.push(t("hire_interview_q_weak", { quote: ev.quote.slice(0, 90) }));
    } else {
      questions.push(t("hire_interview_q_strong", { quote: ev.quote.slice(0, 90) }));
    }
  }
  if (evaluation.flags.includes("inconsistent_extraction")) {
    questions.push(t("hire_interview_q_inconsistent"));
  }
  return (
    <div className="card card-pad" style={{ marginTop: 12 }}>
      <div style={{ fontWeight: 620, marginBottom: 6 }}>{t("hire_interview_kit")}</div>
      <ol className="small" style={{ margin: 0, paddingLeft: 18, lineHeight: 1.7 }}>
        {questions.map((q, i) => <li key={i}>{q}</li>)}
      </ol>
      <div className="small faint" style={{ marginTop: 6 }}>{t("hire_interview_no_model")}</div>
    </div>
  );
}

function ComparePanel({ applicationIds, onClear }: { applicationIds: string[]; onClear: () => void }) {
  const t = useT();
  const evalQueries = useQuery({
    queryKey: ["compare", applicationIds.join(",")],
    queryFn: async () => {
      const rows: { id: string; evaluation: Evaluation | null }[] = [];
      for (const id of applicationIds.slice(0, 3)) {
        const evaluation = await command<Evaluation | null>("evaluation_for", { application_id: id });
        rows.push({ id, evaluation });
      }
      return rows;
    },
  });
  const rows = evalQueries.data ?? [];
  return (
    <div className="card card-pad" style={{ marginTop: 10 }}>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>{t("hire_compare", { count: rows.length })}</div>
        <button className="btn sm" onClick={onClear}>{t("common_clear")}</button>
      </div>
      {rows.length === 0 ? <div className="small muted">{t("loading")}</div> : (
        <div className="grid" style={{ gap: 8 }}>
          {rows.map(({ id, evaluation }) => (
            <div key={id} className="row small" style={{ justifyContent: "space-between", gap: 8 }}>
              <span className="mono faint">{id.slice(0, 6)}</span>
              <span style={{ fontWeight: 600 }}>{evaluation ? `${(evaluation.overall_bp / 100).toFixed(1)}%` : t("hire_no_score")}</span>
              <span className="muted">{evaluation ? Object.entries(evaluation.dimension_scores).map(([k, v]) => `${k} ${(v / 100).toFixed(0)}`).join(" · ") : "—"}</span>
              <span className="faint">{evaluation?.flags.join(", ") || t("hire_no_flags")}</span>
            </div>
          ))}
        </div>
      )}
      <div className="small faint" style={{ marginTop: 6 }}>{t("hire_scores_only")}</div>
    </div>
  );
}
