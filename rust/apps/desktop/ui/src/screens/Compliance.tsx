import { useState } from "react";
import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, Plus, ShieldCheck } from "lucide-react";
import { command, formatDateTime } from "../api";
import type {
  BreachIncident,
  Candidate,
  ConsentRecord,
  EmployeeArchiveRecord,
  EmployeeArchiveVerification,
  Employee,
  EmployeeRetentionPreview,
  EmployeeRetentionResult,
  ErasureRequest,
  RetentionDueItem,
  RetentionHold,
  RetentionPolicy,
} from "../types";
import { ConfirmDialog, ErrorBox, Field, Modal, ReasonDialog, StatusPill, errorMessage, PasswordField } from "../components/ui";
import { EmployeePicker } from "../components/EmployeePicker";
import { VirtualList } from "../components/VirtualList";
import { useT } from "../i18n";
import { canMutate } from "../roles";
import type { SessionView } from "../types";

function message(caught: unknown): string {
  return errorMessage(caught);
}

export function ComplianceSection({ onError, session }: { onError: (error: string | null) => void; session?: SessionView }) {
  const readOnly = !canMutate(session?.role);
  const t = useT();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [erasureOpen, setErasureOpen] = useState(false);
  const [breachOpen, setBreachOpen] = useState(false);
  const [holdOpen, setHoldOpen] = useState(false);
  const [executeOpen, setExecuteOpen] = useState<ErasureRequest | null>(null);
  const [purgeOpen, setPurgeOpen] = useState(false);
  const [retentionFor, setRetentionFor] = useState<RetentionDueItem | null>(null);
  const [policyFor, setPolicyFor] = useState<RetentionPolicy | "new" | null>(null);
  const [releaseHoldFor, setReleaseHoldFor] = useState<RetentionHold | null>(null);
  const [approveErasureFor, setApproveErasureFor] = useState<ErasureRequest | null>(null);
  const [approvePassword, setApprovePassword] = useState("");
  const [rejectErasureFor, setRejectErasureFor] = useState<ErasureRequest | null>(null);
  const [containBreachFor, setContainBreachFor] = useState<BreachIncident | null>(null);
  const [closeBreachFor, setCloseBreachFor] = useState<BreachIncident | null>(null);

  const policies = useQuery({
    queryKey: ["retention-policies"],
    queryFn: () => command<RetentionPolicy[]>("list_retention_policies"),
  });
  const sweep = useQuery({
    queryKey: ["retention-sweep"],
    queryFn: () =>
      command<RetentionDueItem[]>("retention_sweep"),
  });
  const holds = useQuery({
    queryKey: ["retention-holds"],
    queryFn: () => command<RetentionHold[]>("list_retention_holds"),
  });
  const erasures = useQuery({
    queryKey: ["erasure-requests"],
    queryFn: () => command<ErasureRequest[]>("list_erasure_requests"),
  });
  const breaches = useQuery({
    queryKey: ["breaches"],
    queryFn: () => command<BreachIncident[]>("list_breaches"),
  });

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["retention-policies"] }),
      queryClient.invalidateQueries({ queryKey: ["retention-sweep"] }),
      queryClient.invalidateQueries({ queryKey: ["retention-holds"] }),
      queryClient.invalidateQueries({ queryKey: ["erasure-requests"] }),
      queryClient.invalidateQueries({ queryKey: ["breaches"] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
      queryClient.invalidateQueries({ queryKey: ["candidates"] }),
      queryClient.invalidateQueries({ queryKey: ["employees"] }),
    ]);
  }

  async function act(action: () => Promise<unknown>) {
    if (readOnly) {
      onError(t("role_readonly_note"));
      return;
    }
    setBusy(true);
    onError(null);
    try {
      await action();
      await refresh();
    } catch (caught) {
      onError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const due = sweep.data ?? [];
  const unblockedCandidates = due.filter((item) => item.subject_type === "candidate" && !item.blocked_by_hold);

  const failedQueries = [policies, sweep, holds, erasures, breaches].filter((query) => query.isError);

  return (
    <div className="grid" style={{ gap: 18 }}>
      {failedQueries.length > 0 ? (
        <ErrorBox>
          {errorMessage(failedQueries[0].error)}{" "}
          <button
            className="btn sm"
            type="button"
            onClick={() => {
              for (const query of failedQueries) void query.refetch();
            }}
          >
            {t("retry")}
          </button>
        </ErrorBox>
      ) : null}
      <section className="card">
        <div className="card-head">
          <ShieldCheck size={15} />
          <h2>{t("compliance_retention")}</h2>
          <span className="sub">
            {t("compliance_active_due", { active: (policies.data ?? []).filter((policy) => policy.active).length, due: due.filter((item) => !item.blocked_by_hold).length })}
          </span>
          <span style={{ marginLeft: "auto", display: "flex", gap: 6 }}>
            {(policies.data ?? []).length === 0 ? (
              <button
                className="btn sm"
                disabled={busy || readOnly}
                onClick={() => act(() => command("seed_retention_policies", {}))}
              >
                {t("compliance_seed")}
              </button>
            ) : null}
            <button className="btn sm" disabled={busy || readOnly} onClick={() => setPolicyFor("new")}>
              <Plus size={13} /> {t("compliance_policy_new")}
            </button>
            {unblockedCandidates.length > 0 ? (
              <button className="btn sm danger" disabled={busy || readOnly} onClick={() => setPurgeOpen(true)}>
                {t("compliance_purge_due", { count: unblockedCandidates.length })}
              </button>
            ) : null}
            <button className="btn sm" disabled={busy || readOnly} onClick={() => setHoldOpen(true)}>
              <Plus size={13} /> {t("compliance_hold")}
            </button>
          </span>
        </div>
        {(policies.data ?? []).length === 0 ? (
          <div className="card-pad small muted">
            {t("compliance_no_policies")}
          </div>
        ) : (
          <table className="table">
            <thead>
              <tr><th scope="col">{t("compliance_col_record")}</th><th scope="col">{t("compliance_col_keep")}</th><th scope="col">{t("compliance_col_then")}</th><th scope="col">{t("compliance_col_basis")}</th><th scope="col">{t("compliance_policy_active")}</th><th scope="col"><span className="sr-only">{t("compliance_policy_edit")}</span></th></tr>
            </thead>
            <tbody>
              {(policies.data ?? []).map((policy) => (
                <tr key={policy.id}>
                  <td>{policy.record_type.replaceAll("_", " ")}</td>
                  <td className="small">{t("compliance_months", { count: policy.retention_months })}</td>
                  <td><StatusPill tone="info" label={policy.action} /></td>
                  <td className="small muted">{policy.legal_basis}</td>
                  <td><StatusPill tone={policy.active ? "ok" : "neutral"} label={policy.active ? t("compliance_policy_active") : t("compliance_policy_inactive")} /></td>
                  <td>
                    <button className="btn sm" disabled={busy || readOnly} onClick={() => setPolicyFor(policy)}>
                      {t("compliance_policy_edit")}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {due.length > 0 ? (
          <div className="card-pad" style={{ borderTop: "1px solid var(--line)" }}>
            <div style={{ fontWeight: 600, marginBottom: 6 }}>{t("compliance_due_under")}</div>
            <VirtualList
              items={due}
              getKey={(item) => `${item.record_type}-${item.subject_id}`}
              ariaLabel={t("compliance_due_aria")}
              height={300}
              estimateSize={62}
              renderRow={(item) => (
                <div className="list-row">
                  <span className={`icon-box ${item.blocked_by_hold ? "warn" : ""}`}>
                    <AlertTriangle size={15} />
                  </span>
                  <div className="grow">
                    <div className="title">{item.subject_name}</div>
                    <div className="meta">
                      {item.record_type} · {t("compliance_created", { date: item.record_created })} · {t("compliance_due_on", { date: item.due_on })} ·{" "}
                      {item.action}
                    </div>
                  </div>
                  <div className="row" style={{ gap: 6 }}>
                    {item.blocked_by_hold ? (
                      <StatusPill tone="warn" label={t("compliance_on_hold")} />
                    ) : (
                      <StatusPill tone="bad" label={t("compliance_due_badge")} />
                    )}
                    {item.subject_type === "employee" ? (
                      <button className="btn sm" disabled={busy || readOnly} onClick={() => setRetentionFor(item)}>
                        {t("retention_review")}
                      </button>
                    ) : null}
                  </div>
                </div>
              )}
            />
          </div>
        ) : null}
        {(holds.data ?? []).length > 0 ? (
          <div className="card-pad" style={{ borderTop: "1px solid var(--line)" }}>
            <div style={{ fontWeight: 600, marginBottom: 6 }}>{t("compliance_holds")}</div>
            <VirtualList
              items={holds.data ?? []}
              getKey={(hold) => hold.id}
              ariaLabel={t("compliance_holds_aria")}
              height={220}
              estimateSize={58}
              renderRow={(hold) => (
                <div className="list-row">
                  <div className="grow">
                    <div className="title">{hold.reason}</div>
                    <div className="meta">
                      {hold.subject_type} {hold.subject_id.slice(0, 8)} · by {hold.created_by.slice(0, 8)}
                      {hold.until ? ` · ${t("compliance_until", { date: hold.until })}` : ` · ${t("compliance_indefinite")}`}
                    </div>
                  </div>
                  <button
                    className="btn sm"
                    disabled={busy || readOnly}
                    onClick={() => setReleaseHoldFor(hold)}
                  >
                    {t("common_release")}
                  </button>
                </div>
              )}
            />
          </div>
        ) : null}
      </section>

      <section className="card">
        <div className="card-head">
          <h2>{t("compliance_erasures")}</h2>
          <span className="sub">{t("compliance_erasures_sub")}</span>
          <button className="btn sm" style={{ marginLeft: "auto" }} disabled={busy || readOnly} onClick={() => setErasureOpen(true)}>
            <Plus size={13} /> {t("compliance_new_request")}
          </button>
        </div>
        {(erasures.data ?? []).length === 0 ? (
          <div className="card-pad small muted">
            {t("compliance_no_erasures")}
          </div>
        ) : (
          <VirtualList
            items={erasures.data ?? []}
            getKey={(request) => request.id}
            ariaLabel={t("compliance_erasure_aria")}
            height={300}
            estimateSize={76}
            renderRow={(request) => (
              <div className="list-row">
                <div className="grow">
                  <div className="title">
                    {request.subject_type} · {request.subject_id.slice(0, 8)}
                  </div>
                  <div className="meta">
                    {request.reason} · {t("compliance_requested", { date: formatDateTime(request.requested_at) })}
                    {request.retained.length > 0 ? ` · ${t("compliance_retained", { items: request.retained.join(", ") })}` : ""}
                  </div>
                </div>
                <StatusPill
                  tone={
                    request.status === "completed"
                      ? "ok"
                      : request.status === "pending"
                        ? "warn"
                        : request.status === "approved"
                          ? "info"
                          : "bad"
                  }
                  label={request.status}
                />
                {request.status === "pending" ? (
                  <span className="row" style={{ gap: 6 }}>
                    <button className="btn sm primary" disabled={busy || readOnly} onClick={() => setApproveErasureFor(request)}>
                      {t("common_approve")}
                    </button>
                    <button className="btn sm" disabled={busy || readOnly} onClick={() => setRejectErasureFor(request)}>
                      {t("common_reject")}
                    </button>
                  </span>
                ) : null}
                {request.status === "approved" ? (
                  <button className="btn sm primary" disabled={busy || readOnly} onClick={() => setExecuteOpen(request)}>
                    {t("common_execute")}
                  </button>
                ) : null}
              </div>
            )}
          />
        )}
      </section>

      <section className="card">
        <div className="card-head">
          <h2>{t("compliance_breaches")}</h2>
          <span className="sub">{t("compliance_breaches_sub")}</span>
          <button className="btn sm" style={{ marginLeft: "auto" }} disabled={busy || readOnly} onClick={() => setBreachOpen(true)}>
            <Plus size={13} /> {t("compliance_report")}
          </button>
        </div>
        {(breaches.data ?? []).length === 0 ? (
          <div className="card-pad small muted">{t("compliance_no_breaches")}</div>
        ) : (
          <VirtualList
            items={breaches.data ?? []}
            getKey={(breach) => breach.id}
            ariaLabel={t("compliance_breaches_aria")}
            height={300}
            estimateSize={70}
            renderRow={(breach) => (
              <div className="list-row">
                <span className={`icon-box ${breach.severity === "critical" || breach.severity === "high" ? "urgent" : breach.severity === "medium" ? "warn" : ""}`}>
                  <AlertTriangle size={15} />
                </span>
                <div className="grow">
                  <div className="title">{breach.title}</div>
                  <div className="meta">
                    {breach.severity} · {breach.description} · {t("compliance_containment_steps", { count: breach.steps.length })}
                  </div>
                </div>
                <StatusPill
                  tone={breach.status === "closed" ? "ok" : breach.status === "open" ? "bad" : "info"}
                  label={breach.status}
                />
                <span className="row" style={{ gap: 6 }}>
                  {breach.status === "open" ? (
                    <button className="btn sm" disabled={busy || readOnly} onClick={() => setContainBreachFor(breach)}>
                      {t("common_contain")}
                    </button>
                  ) : null}
                  {breach.status === "contained" ? (
                    <button className="btn sm" disabled={busy || readOnly} onClick={() => act(() => command("mark_breach_notified", { breach_id: breach.id }))}>
                      {t("compliance_mark_notified")}
                    </button>
                  ) : null}
                  {(breach.status === "contained" || breach.status === "notified") && (
                    <button className="btn sm" disabled={busy || readOnly} onClick={() => setCloseBreachFor(breach)}>
                      {t("close")}
                    </button>
                  )}
                </span>
              </div>
            )}
          />
        )}
      </section>

      {erasureOpen ? (
        <ErasureDialog readOnly={readOnly}
          onClose={() => setErasureOpen(false)}
          onCreated={async () => {
            setErasureOpen(false);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {breachOpen ? (
        <BreachDialog readOnly={readOnly}
          onClose={() => setBreachOpen(false)}
          onCreated={async () => {
            setBreachOpen(false);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {holdOpen ? (
        <HoldDialog readOnly={readOnly}
          onClose={() => setHoldOpen(false)}
          onCreated={async () => {
            setHoldOpen(false);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {policyFor ? (
        <RetentionPolicyDialog
          policy={policyFor === "new" ? null : policyFor}
          onClose={() => setPolicyFor(null)}
          onSaved={async () => {
            setPolicyFor(null);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {purgeOpen ? (
        <PurgeRetentionModal readOnly={readOnly}
          onClose={() => setPurgeOpen(false)}
          onPurged={async () => {
            setPurgeOpen(false);
            await refresh();
          }}
        />
      ) : null}

      {retentionFor ? (
        <EmployeeRetentionModal readOnly={readOnly}
          item={retentionFor}
          onClose={() => setRetentionFor(null)}
          onCompleted={async () => {
            setRetentionFor(null);
            await refresh();
          }}
        />
      ) : null}

      {executeOpen ? (
        <ExecuteDialog readOnly={readOnly}
          request={executeOpen}
          onClose={() => setExecuteOpen(null)}
          onExecuted={async () => {
            setExecuteOpen(null);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}

      {releaseHoldFor ? (
        <ConfirmDialog
          title={t("compliance_release_hold_title")}
          body={t("compliance_release_hold_body", { reason: releaseHoldFor.reason })}
          confirmLabel={t("common_release")}
          busy={busy}
          onClose={() => setReleaseHoldFor(null)}
          onConfirm={() => {
            const hold = releaseHoldFor;
            setReleaseHoldFor(null);
            void act(() => command("release_retention_hold", { hold_id: hold.id }));
          }}
        />
      ) : null}
      {approveErasureFor ? (
        <Modal
          title={t("compliance_erasure_approve_title")}
          subtitle={t("compliance_erasure_approve_body", { reason: approveErasureFor.reason })}
          onClose={() => { setApproveErasureFor(null); setApprovePassword(""); }}
          footer={
            <>
              <button className="btn" type="button" onClick={() => { setApproveErasureFor(null); setApprovePassword(""); }}>{t("cancel")}</button>
              <button className="btn primary" form="approve-erasure-form" type="submit" disabled={busy || !approvePassword}>
                {t("common_approve")}
              </button>
            </>
          }
        >
          <form
            id="approve-erasure-form"
            className="grid"
            style={{ gap: 12 }}
            onSubmit={(event) => {
              event.preventDefault();
              const request = approveErasureFor;
              void act(async () => {
                await command("reauth", { password: approvePassword });
                setApprovePassword("");
                await command("approve_erasure", { request_id: request.id });
              });
              setApproveErasureFor(null);
            }}
          >
            <Field label={t("offboarding_confirm_password")}>
              <PasswordField value={approvePassword} onChange={setApprovePassword} autoComplete="current-password" autoFocus />
            </Field>
          </form>
        </Modal>
      ) : null}
      {rejectErasureFor ? (
        <ReasonDialog
          title={t("compliance_erasure_reject_title")}
          body={t("compliance_erasure_reject_body", { reason: rejectErasureFor.reason })}
          confirmLabel={t("common_reject")}
          danger
          onClose={() => setRejectErasureFor(null)}
          onSubmit={async (reason) => {
            await command("reject_erasure", { request_id: rejectErasureFor.id, reason });
            await refresh();
          }}
        />
      ) : null}
      {containBreachFor ? (
        <ReasonDialog
          title={t("compliance_breach_contain_title")}
          body={t("compliance_breach_contain_body", { title: containBreachFor.title })}
          confirmLabel={t("common_contain")}
          onClose={() => setContainBreachFor(null)}
          onSubmit={async (step) => {
            await command("contain_breach", { breach_id: containBreachFor.id, step });
            await refresh();
          }}
        />
      ) : null}
      {closeBreachFor ? (
        <ConfirmDialog
          title={t("compliance_breach_close_title")}
          body={t("compliance_breach_close_body", { title: closeBreachFor.title })}
          confirmLabel={t("close")}
          busy={busy}
          onClose={() => setCloseBreachFor(null)}
          onConfirm={() => {
            const breach = closeBreachFor;
            setCloseBreachFor(null);
            void act(() => command("close_breach", { breach_id: breach.id }));
          }}
        />
      ) : null}
    </div>
  );
}

function ErasureDialog({
  onClose,
  onCreated,
  onError,
  readOnly = false,
}: {
  onClose: () => void;
  onCreated: () => Promise<void>;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const [subjectType, setSubjectType] = useState("candidate");
  const [subjectId, setSubjectId] = useState("");
  const [pickedEmployee, setPickedEmployee] = useState<Employee | null>(null);
  const [candidateQuery, setCandidateQuery] = useState("");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Server-side candidate search (bounded): the picker never loads the
  // whole candidate table into the renderer.
  const candidateList = useQuery({
    queryKey: ["candidates-erasure", candidateQuery.trim()],
    queryFn: () =>
      command<Candidate[]>("search_candidates", { query: candidateQuery.trim(), limit: 30 }),
    enabled: subjectType === "candidate",
    placeholderData: keepPreviousData,
  });

  const filteredCandidates = candidateList.data ?? [];

  const resolvedId = subjectType === "employee" ? (pickedEmployee?.id ?? "") : subjectId;

  async function submit(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("create_erasure_request", {
        subject_type: subjectType,
        subject_id: resolvedId,
        reason,
      });
      await onCreated();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("compliance_erasure_title")}
      subtitle={t("compliance_erasure_sub")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="erasure-form" type="submit" disabled={busy || !resolvedId || reason.trim().length < 10}>
            {busy ? t("common_saving") : t("compliance_create_request")}
          </button>
        </>
      }
    >
      <form id="erasure-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("compliance_subject_type")}>
          <select
            value={subjectType}
            onChange={(event) => {
              setSubjectType(event.target.value);
              setSubjectId("");
              setPickedEmployee(null);
            }}
          >
            <option value="candidate">{t("compliance_candidate")}</option>
            <option value="employee">{t("common_employee")}</option>
          </select>
        </Field>
        {subjectType === "employee" ? (
          <Field label={t("common_employee")} hint={t("compliance_pick_employee_hint")}>
            <EmployeePicker value={pickedEmployee} onChange={setPickedEmployee} />
          </Field>
        ) : (
          <div className="grid" style={{ gap: 6 }}>
            <Field label={t("compliance_pick_candidate")} hint={t("compliance_pick_candidate_hint")}>
              <input
                type="search"
                value={candidateQuery}
                onChange={(event) => setCandidateQuery(event.target.value)}
                placeholder={t("vault_search_placeholder")}
              />
            </Field>
            <select
              value={subjectId}
              onChange={(event) => setSubjectId(event.target.value)}
              aria-label={t("compliance_pick_candidate")}
              size={Math.min(6, Math.max(2, filteredCandidates.length))}
            >
              {filteredCandidates.map((candidate) => (
                <option key={candidate.id} value={candidate.id}>
                  {candidate.full_name}{candidate.email ? ` · ${candidate.email}` : ""}
                </option>
              ))}
            </select>
            {candidateList.isLoading ? <span className="small faint">{t("loading")}</span> : null}
            {!candidateList.isLoading && filteredCandidates.length === 0 ? (
              <span className="small faint">{t("common_no_results")}</span>
            ) : null}
          </div>
        )}
        <Field label={t("common_reason")}>
          <textarea value={reason} onChange={(event) => setReason(event.target.value)} style={{ minHeight: 80 }} />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function EmployeeRetentionModal({
  item,
  onClose,
  onCompleted,
  readOnly = false,
}: {
  item: RetentionDueItem;
  onClose: () => void;
  onCompleted: () => Promise<void>;
  readOnly?: boolean;
}) {
  const t = useT();
  const preview = useQuery({
    queryKey: ["employee-retention-preview", item.subject_id],
    queryFn: () => command<EmployeeRetentionPreview>("employee_retention_preview", { employee_id: item.subject_id }),
  });
  const defaultArchiveName = `employee-${item.subject_id.slice(0, 8)}.hrarchive`;
  // The destination is a native save-dialog choice (single-use approved
  // path in the shell); there is deliberately no free-text path field.
  const [path, setPath] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [passphraseConfirmation, setPassphraseConfirmation] = useState("");
  const [confirmation, setConfirmation] = useState("");
  const [reason, setReason] = useState("");
  const [password, setPassword] = useState("");
  const [acknowledged, setAcknowledged] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<EmployeeRetentionResult | null>(null);
  const [verifyState, setVerifyState] = useState<string | null>(null);
  const archives = useQuery({
    queryKey: ["employee-archives", item.subject_id],
    queryFn: () => command<EmployeeArchiveRecord[]>("employee_archives", { employee_id: item.subject_id }),
  });
  const data = preview.data;

  async function chooseArchivePath() {
    setError(null);
    try {
      const picked = await command<string | null>("pick_save_file", {
        default_name: path || defaultArchiveName,
        filter_name: "HRAgents employee archive",
        extension: "hrarchive",
      });
      if (picked) setPath(picked);
    } catch (caught) {
      setError(message(caught));
    }
  }

  async function verifyArchive() {
    setVerifyState(null);
    setError(null);
    try {
      const picked = await command<string | null>("pick_open_file", {
        filter_name: "HRAgents employee archive",
        extension: "hrarchive",
      });
      if (!picked) return;
      const verification = await command<EmployeeArchiveVerification>("verify_employee_archive", {
        path: picked,
        passphrase,
      });
      setVerifyState(
        t("retention_archive_verified", {
          name: verification.employee_name,
          documents: verification.documents,
          payroll: verification.payroll_runs,
        }),
      );
    } catch (caught) {
      setError(message(caught));
    }
  }
  const close = () => {
    if (result) void onCompleted();
    else onClose();
  };

  async function run(archive: boolean) {
    if (readOnly) return;
    if (!data) return;
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      const next = archive
        ? await command<EmployeeRetentionResult>("archive_and_anonymize_employee", {
            input: {
              employee_id: item.subject_id,
              path,
              passphrase,
              passphrase_confirmation: passphraseConfirmation,
              confirmation,
              reason,
            },
          })
        : await command<EmployeeRetentionResult>("anonymize_employee", {
            input: { employee_id: item.subject_id, confirmation, reason },
          });
      setResult(next);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const ready = Boolean(data?.eligible && acknowledged && confirmation === data.employee_no && reason.trim().length >= 10 && password);
  const archiveReady = ready && path.trim().length > 0 && passphrase.length >= 12 && passphrase === passphraseConfirmation;

  return (
    <Modal
      title={t("retention_title", { name: item.subject_name })}
      subtitle={t("retention_subtitle")}
      onClose={close}
      wide
      footer={
        <>
          <button className="btn" type="button" onClick={close} disabled={busy}>{result ? t("close") : t("cancel")}</button>
          {!result ? (
            <>
              <button className="btn danger" type="button" disabled={busy || !ready} onClick={() => void run(false)}>
                {t("retention_anonymize")}
              </button>
              <button className="btn primary" type="button" disabled={busy || !archiveReady} onClick={() => void run(true)}>
                {t("retention_archive")}
              </button>
            </>
          ) : null}
        </>
      }
    >
      <div className="grid" style={{ gap: 12 }}>
        {preview.isLoading ? <div className="empty">{t("common_loading")}</div> : null}
        {preview.isError ? <ErrorBox>{message(preview.error)}</ErrorBox> : null}
        {data ? (
          <>
            <div className="grid three-col">
              <div className="card card-pad"><div className="small muted">{t("retention_documents")}</div><div>{data.documents}</div></div>
              <div className="card card-pad"><div className="small muted">{t("retention_payroll")}</div><div>{data.payroll_runs}</div></div>
              <div className="card card-pad"><div className="small muted">{t("retention_audit")}</div><div>{data.audit_entries}</div></div>
            </div>
            {data.block_reasons.length > 0 ? (
              <div className="notice">
                <AlertTriangle size={15} />
                <div>{data.block_reasons.join(" · ")}</div>
              </div>
            ) : null}
            {(archives.data ?? []).length > 0 ? (
              <div className="small muted">
                <div>{t("retention_prior_archives")}</div>
                <ul style={{ margin: "4px 0 0", paddingLeft: 18 }}>
                  {(archives.data ?? []).map((record) => (
                    <li key={record.id}>
                      {record.archive_name} · {formatDateTime(record.created_at)} ·{" "}
                      <span className="mono">{record.archive_sha256.slice(0, 16)}…</span>
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}
            <div className="notice">
              <ShieldCheck size={15} />
              <div>
                {t("retention_residual")}
                <ul style={{ margin: "6px 0 0", paddingLeft: 18 }}>
                  {data.residual_pii.map((line) => <li key={line}>{line}</li>)}
                </ul>
              </div>
            </div>
          </>
        ) : null}
        {result ? (
          <div className="notice">
            <CheckCircle2 size={15} />
            <div>
              {t("retention_done", { count: result.documents_queued })}
              {result.archive ? (
                <div className="mono" style={{ marginTop: 4 }}>
                  {result.archive.archive_name} · {result.archive.archive_sha256}
                </div>
              ) : null}
              {result.archive ? (
                <div style={{ marginTop: 8 }}>
                  <button className="btn sm" type="button" onClick={() => void verifyArchive()} disabled={!passphrase}>
                    {t("retention_verify_archive")}
                  </button>
                  {verifyState ? <div className="small" style={{ marginTop: 6 }}>{verifyState}</div> : null}
                </div>
              ) : null}
            </div>
          </div>
        ) : (
          <div className="grid" style={{ gap: 10 }}>
            <Field label={t("retention_employee_no")} hint={data?.employee_no}>
              <input value={confirmation} onChange={(event) => setConfirmation(event.target.value)} autoComplete="off" />
            </Field>
            <Field label={t("common_reason")}>
              <textarea value={reason} onChange={(event) => setReason(event.target.value)} rows={3} />
            </Field>
            <Field label={t("retention_archive_path")} hint={t("retention_archive_path_hint")}>
              <div className="row" style={{ gap: 8 }}>
                <input value={path} readOnly placeholder={defaultArchiveName} style={{ flex: 1 }} />
                <button className="btn sm" type="button" onClick={() => void chooseArchivePath()} disabled={busy}>
                  {t("retention_archive_choose")}
                </button>
              </div>
            </Field>
            <div className="form-grid">
              <Field label={t("retention_passphrase")} hint={t("retention_passphrase_hint")}>
                <PasswordField value={passphrase} onChange={setPassphrase} autoComplete="new-password" />
              </Field>
              <Field label={t("retention_passphrase_confirm")}>
                <PasswordField value={passphraseConfirmation} onChange={setPassphraseConfirmation} autoComplete="new-password" />
              </Field>
            </div>
            <Field label={t("offboarding_confirm_password")}>
              <PasswordField value={password} onChange={setPassword} autoComplete="current-password" />
            </Field>
            <label className="row small" style={{ gap: 8 }}>
              <input type="checkbox" checked={acknowledged} onChange={(event) => setAcknowledged(event.target.checked)} />
              {t("retention_acknowledge")}
            </label>
          </div>
        )}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </div>
    </Modal>
  );
}

function PurgeRetentionModal({
  onClose,
  onPurged,
  readOnly = false,
}: {
  onClose: () => void;
  onPurged: () => Promise<void>;
  readOnly?: boolean;
}) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command<string[]>("purge_retention", {
        password,
      });
      await onPurged();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("compliance_purge_title")}
      subtitle={t("compliance_purge_sub")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn danger" form="purge-retention" type="submit" disabled={busy || !password || !confirmed}>
            {busy ? t("compliance_purging") : t("compliance_purge_button")}
          </button>
        </>
      }
    >
      <form id="purge-retention" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <ShieldCheck size={15} />
          <div>
            {t("compliance_purge_notice")}
          </div>
        </div>
        <Field label={t("offboarding_confirm_password")}>
          <PasswordField value={password} onChange={setPassword} autoComplete="current-password" />
        </Field>
        <label className="row small" style={{ gap: 8 }}>
          <input type="checkbox" checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />
          {t("compliance_purge_confirm")}
        </label>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function ExecuteDialog({
  request,
  onClose,
  onExecuted,
  onError,
  readOnly = false,
}: {
  request: ErasureRequest;
  onClose: () => void;
  onExecuted: () => Promise<void>;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const blockers = useQuery({
    queryKey: ["erasure-blockers", request.subject_id],
    queryFn: () => command<RetentionHold[]>("erasure_blockers", { subject_id: request.subject_id }),
  });
  const blockerList = blockers.data ?? [];
  const blocked = blockerList.length > 0;
  // Fail closed: no execution while blockers are unknown (loading) or
  // failed to load (error) — "no data" must never read as "no holds".
  const blockersUnknown = blockers.isLoading || blockers.isError;

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (readOnly || busy || blocked || blockersUnknown) return;
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      await command("execute_erasure", { request_id: request.id });
      await onExecuted();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("compliance_execute_title")}
      subtitle={t("compliance_execute_sub", { type: request.subject_type, id: request.subject_id.slice(0, 8) })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn danger" form="execute-form" type="submit" disabled={busy || !password || blocked || blockersUnknown}>
            {busy ? t("compliance_executing") : t("compliance_execute_now")}
          </button>
        </>
      }
    >
      <form id="execute-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <CheckCircle2 size={15} />
          <div>
            {t("compliance_execute_notice")}
          </div>
        </div>
        {blockers.isError ? (
          <ErrorBox>
            {errorMessage(blockers.error)}{" "}
            <button className="btn sm" type="button" onClick={() => void blockers.refetch()}>
              {t("retry")}
            </button>
          </ErrorBox>
        ) : null}
        {blockers.isLoading ? <div className="small muted">{t("common_loading")}</div> : null}
        {blocked ? (
          <div className="notice">
            <AlertTriangle size={15} />
            <div>
              <div>{t("compliance_execute_blocked")}</div>
              <ul style={{ margin: "6px 0 0", paddingLeft: 18 }}>
                {blockerList.map((hold) => (
                  <li key={hold.id}>{hold.reason} · {formatDateTime(hold.created_at)}</li>
                ))}
              </ul>
            </div>
          </div>
        ) : null}
        <Field label={t("offboarding_confirm_password")}>
          <PasswordField value={password} onChange={setPassword} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function BreachDialog({
  onClose,
  onCreated,
  onError,
  readOnly = false,
}: {
  onClose: () => void;
  onCreated: () => Promise<void>;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [severity, setSeverity] = useState("medium");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("report_breach", { title, description, severity });
      await onCreated();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("compliance_breach_title")}
      subtitle={t("compliance_breach_sub")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="breach-form" type="submit" disabled={busy || title.trim().length < 5 || description.trim().length < 10}>
            {busy ? t("common_saving") : t("compliance_report")}
          </button>
        </>
      }
    >
      <form id="breach-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("common_title")}>
          <input value={title} onChange={(event) => setTitle(event.target.value)} autoFocus />
        </Field>
        <Field label={t("compliance_what_happened")}>
          <textarea value={description} onChange={(event) => setDescription(event.target.value)} style={{ minHeight: 90 }} />
        </Field>
        <Field label={t("compliance_severity")}>
          <select value={severity} onChange={(event) => setSeverity(event.target.value)}>
            <option value="low">{t("compliance_low")}</option>
            <option value="medium">{t("compliance_medium")}</option>
            <option value="high">{t("compliance_high")}</option>
            <option value="critical">{t("compliance_critical")}</option>
          </select>
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function HoldDialog({
  onClose,
  onCreated,
  onError,
  readOnly = false,
}: {
  onClose: () => void;
  onCreated: () => Promise<void>;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const [subjectType, setSubjectType] = useState("candidate");
  const [subjectId, setSubjectId] = useState("");
  const [reason, setReason] = useState("");
  const [until, setUntil] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("create_retention_hold", {
        subject_type: subjectType,
        subject_id: subjectId,
        reason,
        until: until || null,
      });
      await onCreated();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("compliance_hold_title")}
      subtitle={t("compliance_hold_sub")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="hold-form" type="submit" disabled={busy || !subjectId || reason.trim().length < 5}>
            {busy ? t("common_saving") : t("compliance_place_hold")}
          </button>
        </>
      }
    >
      <form id="hold-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("compliance_subject_type")}>
          <select value={subjectType} onChange={(event) => setSubjectType(event.target.value)}>
            <option value="candidate">{t("compliance_candidate")}</option>
            <option value="employee">{t("common_employee")}</option>
          </select>
        </Field>
        <Field label={t("compliance_subject_id")}>
          <input value={subjectId} onChange={(event) => setSubjectId(event.target.value)} required />
        </Field>
        <Field label={t("common_reason")}>
          <input value={reason} onChange={(event) => setReason(event.target.value)} placeholder={t("compliance_hold_reason_placeholder")} />
        </Field>
        <Field label={t("compliance_until_optional")}>
          <input type="date" value={until} onChange={(event) => setUntil(event.target.value)} />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

export function ConsentLine({
  candidateId,
  consent,
  onChanged,
  readOnly = false,
}: {
  candidateId: string;
  consent: string;
  onChanged?: () => void | Promise<void>;
  readOnly?: boolean;
}) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [grantOpen, setGrantOpen] = useState(false);
  const [withdrawOpen, setWithdrawOpen] = useState(false);
  const record = useQuery({
    queryKey: ["consent-record", candidateId],
    queryFn: () =>
      command<ConsentRecord | null>("consent_for", {
        subject_type: "candidate",
        subject_id: candidateId,
      }),
  });

  async function grant(source: string) {
    if (readOnly) return;
    setBusy(true);
    setError(null);
    try {
      await command("grant_consent", {
        subject_type: "candidate",
        subject_id: candidateId,
        purpose: "recruitment",
        source,
      });
      if (onChanged) await onChanged();
    } catch (caught) {
      setError(message(caught));
      throw caught;
    } finally {
      setBusy(false);
    }
  }

  async function withdraw(reason: string) {
    if (readOnly) return;
    setBusy(true);
    setError(null);
    try {
      await command("withdraw_consent", {
        subject_type: "candidate",
        subject_id: candidateId,
        reason,
      });
      if (onChanged) await onChanged();
    } catch (caught) {
      setError(message(caught));
      throw caught;
    } finally {
      setBusy(false);
    }
  }

  return (
    <span className="row" style={{ gap: 6 }}>
      <StatusPill
        tone={consent === "granted" ? "ok" : consent === "withdrawn" ? "bad" : "warn"}
        label={t("hire_consent_status", { status: consent })}
      />
      {consent === "granted" ? (
        <button className="btn sm ghost" disabled={busy} onClick={() => setWithdrawOpen(true)}>
          {t("compliance_withdraw")}
        </button>
      ) : (
        <button className="btn sm" disabled={busy} onClick={() => setGrantOpen(true)}>
          {t("compliance_record_consent")}
        </button>
      )}
      {error ? <span className="small" style={{ color: "var(--danger)" }}>{error}</span> : null}
      {record.data ? (
        <span className="small faint">
          {t("compliance_consent_record", {
            purpose: record.data.purpose,
            state: record.data.state,
            source: record.data.source,
            when: formatDateTime(record.data.granted_at ?? record.data.withdrawn_at),
          })}
        </span>
      ) : null}
      {grantOpen ? (
        <ReasonDialog
          title={t("compliance_consent_grant_title")}
          confirmLabel={t("compliance_record_consent")}
          reasonLabel={t("compliance_consent_source_label")}
          minLength={3}
          onClose={() => setGrantOpen(false)}
          onSubmit={async (source) => {
            await grant(source);
          }}
        />
      ) : null}
      {withdrawOpen ? (
        <ReasonDialog
          title={t("compliance_consent_withdraw_title")}
          confirmLabel={t("compliance_withdraw")}
          danger
          minLength={5}
          onClose={() => setWithdrawOpen(false)}
          onSubmit={async (reason) => {
            await withdraw(reason);
          }}
        />
      ) : null}
    </span>
  );
}

const POLICY_RECORD_TYPES = [
  "candidate",
  "application",
  "communication",
  "employee_contact",
  "payroll_run",
  "audit_log",
] as const;

function RetentionPolicyDialog({
  policy,
  onClose,
  onSaved,
  onError,
}: {
  policy: RetentionPolicy | null;
  onClose: () => void;
  onSaved: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const [recordType, setRecordType] = useState(policy?.record_type ?? "candidate");
  const [months, setMonths] = useState(String(policy?.retention_months ?? 24));
  const [action, setAction] = useState<RetentionPolicy["action"]>(policy?.action ?? "purge");
  const [basis, setBasis] = useState(policy?.legal_basis ?? "");
  const [active, setActive] = useState(policy?.active ?? true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    onError(null);
    try {
      const input = {
        record_type: recordType,
        retention_months: Number(months),
        action,
        legal_basis: basis.trim(),
        active,
      };
      if (policy) {
        await command("update_retention_policy", { policy_id: policy.id, input });
      } else {
        await command("create_retention_policy", { input });
      }
      await onSaved();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={policy ? t("compliance_policy_edit") : t("compliance_policy_new")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" type="button" onClick={onClose}>{t("cancel")}</button>
          <button
            className="btn primary"
            form="retention-policy-form"
            type="submit"
            disabled={busy || basis.trim().length < 3 || !Number.isFinite(Number(months)) || Number(months) < 0}
          >
            {busy ? t("common_saving") : t("compliance_policy_edit")}
          </button>
        </>
      }
    >
      <form id="retention-policy-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("compliance_policy_type")}>
          <select value={recordType} disabled={policy !== null} onChange={(event) => setRecordType(event.target.value)}>
            {POLICY_RECORD_TYPES.map((kind) => (
              <option key={kind} value={kind}>{kind.replaceAll("_", " ")}</option>
            ))}
          </select>
        </Field>
        <Field label={t("compliance_policy_months")}>
          <input type="number" min={0} max={1200} value={months} onChange={(event) => setMonths(event.target.value)} required />
        </Field>
        <Field label={t("compliance_policy_action")}>
          <select value={action} onChange={(event) => setAction(event.target.value as RetentionPolicy["action"])}>
            <option value="purge">purge</option>
            <option value="anonymize">anonymize</option>
            <option value="archive">archive</option>
          </select>
        </Field>
        <Field label={t("compliance_policy_basis")}>
          <input value={basis} onChange={(event) => setBasis(event.target.value)} required />
        </Field>
        <label className="row small" style={{ gap: 8 }}>
          <input type="checkbox" checked={active} onChange={(event) => setActive(event.target.checked)} />
          {t("compliance_policy_active")}
        </label>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}
