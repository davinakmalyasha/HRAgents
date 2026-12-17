import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  Building2,
  Check,
  CheckCircle2,
  Database,
  HardDriveDownload,
  KeyRound,
  Lock,
  Mail,
  MessageCircle,
  Brain,
  Plus,
  RefreshCw,
  ShieldCheck,
  Users,
} from "lucide-react";
import { businessToday, command, formatDateTime, isDesktop } from "../api";
import type {
  AppInfo,
  AuditAnchorStatus,
  AuditPageView,
  AuditVerification,
  CompanyProfileView,
  EffectStatusView,
  EmailConfigView,
  EmailOutboxEntry,
  EmployeeCsvOutcome,
  ImportOutcome,
  MessagingConfigInput,
  MessagingConfigView,
  MessagingDeliveryStatus,
  MessagingOutboxEntry,
  OperatorView,
  PsychProviderConfigInput,
  PsychProviderConfigView,
  ProviderCheckView,
  ProviderConfigView,
  ProviderPreset,
  RateTable,
  SessionView,
  StatutoryReviewStatus,
} from "../types";
import { ConfirmDialog, ErrorBox, Field, Modal, QueryState, StatusPill, errorMessage, PasswordField, useToast } from "../components/ui";
import { AnchorStatusCard } from "../components/AuditAnchor";
import { useLanguage, useTheme, useT } from "../i18n";
import { canAdmin, canMutate } from "../roles";
import {
  checkForUpdate,
  installUpdate,
  setAutoInstall,
  updatePhaseText,
  updateProgressPercent,
  useUpdater,
} from "../updater";
import i18nStatus from "../i18n.status.json";
import i18nReview from "../i18n.review.json";
import { ComplianceSection } from "./Compliance";

interface PublicHoliday {
  date: string;
  name: string;
}

const WEEKDAY_OPTIONS = [
  { bit: 0, key: "people_weekday_mon" },
  { bit: 1, key: "people_weekday_tue" },
  { bit: 2, key: "people_weekday_wed" },
  { bit: 3, key: "people_weekday_thu" },
  { bit: 4, key: "people_weekday_fri" },
  { bit: 5, key: "people_weekday_sat" },
  { bit: 6, key: "people_weekday_sun" },
] as const;

export function Settings({ session, focusId }: { session: SessionView; focusId?: string | null }) {
  const readOnly = !canMutate(session.role);
  const canAdminRole = canAdmin(session.role);
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const { theme, resolved, setTheme } = useTheme();
  const [language, setLanguage] = useLanguage();
  const [verifyResult, setVerifyResult] = useState<AuditVerification | null>(null);
  const [verifyError, setVerifyError] = useState<string | null>(null);
  const [auditFilter, setAuditFilter] = useState("");
  const [auditPage, setAuditPage] = useState(0);
  type SettingsTab = "general" | "access" | "provider" | "email" | "backup-audit" | "data-tools";
  // Deep links (Today → erasure/breach) land on the compliance/audit tab.
  const [tab, setTab] = useState<SettingsTab>(focusId ? "backup-audit" : "general");
  const [recoveryOpen, setRecoveryOpen] = useState(false);
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [operatorOpen, setOperatorOpen] = useState(false);
  const [complianceError, setComplianceError] = useState<string | null>(null);
  const [backupPath, setBackupPath] = useState(() => {
    const now = new Date();
    const stamp = `${businessToday()}-${String(now.getHours()).padStart(2, "0")}${String(now.getMinutes()).padStart(2, "0")}`;
    return `hragents-backup-${stamp}.hrbackup`;
  });
  const [exportPath, setExportPath] = useState("audit-export.json");
  const [exportResult, setExportResult] = useState<string | null>(null);
  const [exportError, setExportError] = useState<string | null>(null);
  const [diagnosticPath, setDiagnosticPath] = useState("hragents-diagnostics.json");
  const [diagnosticResult, setDiagnosticResult] = useState<string | null>(null);
  const [diagnosticError, setDiagnosticError] = useState<string | null>(null);
  const [backupResult, setBackupResult] = useState<string | null>(null);
  const [backupError, setBackupError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [companyOpen, setCompanyOpen] = useState(false);
  const [legalName, setLegalName] = useState("");
  const [companyNpwp, setCompanyNpwp] = useState("");
  const [companyAddress, setCompanyAddress] = useState("");
  const [companyError, setCompanyError] = useState<string | null>(null);
  const [companyBusy, setCompanyBusy] = useState(false);
  const [idleMinutes, setIdleMinutes] = useState(15);
  const [idleError, setIdleError] = useState<string | null>(null);
  const [idlePassword, setIdlePassword] = useState("");
  const [idleBusy, setIdleBusy] = useState(false);
  const [workweekMask, setWorkweekMask] = useState<number | null>(null);
  const [workweekPassword, setWorkweekPassword] = useState("");
  const [workweekBusy, setWorkweekBusy] = useState(false);
  const [workweekError, setWorkweekError] = useState<string | null>(null);
  const [workweekSaved, setWorkweekSaved] = useState(false);
  // Adopt each setting into local edit state once (like the agent-config
  // pattern below): a later refetch must not clobber unsaved edits.
  const idleAdopted = useRef(false);
  const workweekAdopted = useRef(false);
  const [disableFor, setDisableFor] = useState<OperatorView | null>(null);
  const [enableFor, setEnableFor] = useState<OperatorView | null>(null);
  const [removeWrapFor, setRemoveWrapFor] = useState<OperatorView | null>(null);
  const [roleFor, setRoleFor] = useState<OperatorView | null>(null);

  const info = useQuery({ queryKey: ["app-info"], queryFn: () => command<AppInfo>("app_info"), enabled: tab === "general" });
  const company = useQuery({
    queryKey: ["company-profile"],
    queryFn: () => command<CompanyProfileView>("company_profile"),
    enabled: tab === "general",
  });
  const AUDIT_PAGE_SIZE = 50;
  const audit = useQuery({
    queryKey: ["audit-recent", auditFilter.trim(), auditPage],
    queryFn: () =>
      command<AuditPageView>("audit_recent_filtered", {
        filter: auditFilter.trim(),
        limit: AUDIT_PAGE_SIZE,
        offset: auditPage * AUDIT_PAGE_SIZE,
      }),
    enabled: tab === "backup-audit",
  });
  const anchor = useQuery({
    queryKey: ["audit-anchor"],
    queryFn: () => command<AuditAnchorStatus>("audit_anchor_status"),
    enabled: tab === "backup-audit",
  });
  const effects = useQuery({
    queryKey: ["effect-status"],
    queryFn: () => command<EffectStatusView>("effect_status"),
    enabled: tab === "backup-audit",
  });
  const backupHealth = useQuery({
    queryKey: ["backup-health"],
    queryFn: async () => {
      const raw = await command<unknown>("setting_get", { key: "backup.health" });
      if (typeof raw === "string") {
        try {
          return JSON.parse(raw) as { last_success_at?: number; last_error?: string; last_error_at?: number };
        } catch {
          return null;
        }
      }
      return (raw as { last_success_at?: number; last_error?: string; last_error_at?: number } | null) ?? null;
    },
    enabled: tab === "backup-audit",
  });
  const operators = useQuery({ queryKey: ["operators"], queryFn: () => command<OperatorView[]>("list_operators"), enabled: tab === "access" || tab === "backup-audit" });
  const tables = useQuery({ queryKey: ["rate-tables"], queryFn: () => command<RateTable[]>("rate_tables"), enabled: tab === "backup-audit" });
  const tableReviews = useQuery({
    queryKey: ["rate-table-review-status"],
    queryFn: () => command<StatutoryReviewStatus[]>("rate_table_review_status"),
    enabled: tab === "backup-audit",
  });
  const idle = useQuery({
    queryKey: ["idle-lock"],
    queryFn: () => command<number | null>("setting_get", { key: "security.idle_lock_minutes" }),
    enabled: tab === "general",
  });
  const workweek = useQuery({
    queryKey: ["workweek-mask"],
    queryFn: () => command<number>("workweek_mask"),
    enabled: tab === "general",
  });
  const required = new Set(["bpjs_kesehatan", "bpjs_ketenagakerjaan_jht", "bpjs_ketenagakerjaan_jp", "bpjs_jkk", "bpjs_jkm", "pph21_ter", "pph21_ptkp"]);
  const verifiedRequired = (tables.data ?? []).filter((table) => table.verified && required.has(table.kind)).length;
  const reviewedRequired = (tables.data ?? []).filter((table) => table.verified && required.has(table.kind) && tableReviews.data?.find((item) => item.subject_id === table.id)?.reviewed).length;
  const currentUsername = operators.data?.find((operator) => operator.id === session.operator_id)?.username;
  const bahasaReview = (i18nReview as {
    review: null | { reviewer_name: string; reviewed_on: string; reference: string; catalog_hash: string };
  }).review;
  const bahasaReviewCurrent = bahasaReview?.catalog_hash === i18nStatus.hash;

  useEffect(() => {
    if (!idleAdopted.current && typeof idle.data === "number") {
      idleAdopted.current = true;
      setIdleMinutes(idle.data);
    }
  }, [idle.data]);

  useEffect(() => {
    if (!workweekAdopted.current && typeof workweek.data === "number") {
      workweekAdopted.current = true;
      setWorkweekMask(workweek.data);
    }
  }, [workweek.data]);

  async function saveWorkweek(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    if (workweekMask == null) return;
    setWorkweekBusy(true);
    setWorkweekError(null);
    setWorkweekSaved(false);
    try {
      await command("set_workweek_mask", { mask: workweekMask, password: workweekPassword });
      setWorkweekPassword("");
      setWorkweekSaved(true);
      await queryClient.invalidateQueries({ queryKey: ["workweek-mask"] });
      toast.ok(t("ui_saved"));
    } catch (caught) {
      setWorkweekError(message(caught));
    } finally {
      setWorkweekBusy(false);
    }
  }

  // Desktop paths are single-use dialog approvals: an export click must
  // consume a freshly picked path, never a stale field value (which the
  // shell rightly refuses on the second click). Returns null on cancel.
  async function pickFreshPath(
    current: string,
    extension: string,
    filterName: string,
  ): Promise<string | null> {
    if (!isDesktop) return current;
    return command<string | null>("pick_save_file", {
      default_name: current,
      filter_name: filterName,
      extension,
    });
  }

  async function browseForPath(
    current: string,
    extension: string,
    filterName: string,
    setPath: (path: string) => void,
  ) {
    try {
      const picked = await command<string | null>("pick_save_file", {
        default_name: current,
        filter_name: filterName,
        extension,
      });
      if (picked) setPath(picked);
    } catch (caught) {
      setComplianceError(message(caught));
    }
  }

  async function verify() {
    setBusy(true);
    setVerifyError(null);
    try {
      setVerifyResult(await command<AuditVerification>("audit_verify"));
    } catch (caught) {
      setVerifyError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function saveIdle(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setIdleBusy(true);
    setIdleError(null);
    try {
      await command("set_idle_lock_minutes", { minutes: idleMinutes, password: idlePassword });
      setIdlePassword("");
      await queryClient.invalidateQueries({ queryKey: ["idle-lock"] });
      toast.ok(t("ui_saved"));
    } catch (caught) {
      setIdleError(message(caught));
    } finally {
      setIdleBusy(false);
    }
  }

  async function backup() {
    if (readOnly) return;
    setBusy(true);
    setBackupResult(null);
    setBackupError(null);
    try {
      let target = backupPath;
      if (isDesktop) {
        const picked = await command<string | null>("pick_save_file", {
          default_name: backupPath,
          filter_name: "HRAgents backup",
          extension: "hrbackup",
        });
        if (!picked) {
          setBusy(false);
          return;
        }
        target = picked;
        setBackupPath(picked);
      }
      const size = await command<number>("backup_set", { path: target });
      setBackupResult(t("settings_backup_written", { size: (size / 1024).toFixed(0) }));
      const now = new Date();
      const stamp = `${businessToday()}-${String(now.getHours()).padStart(2, "0")}${String(now.getMinutes()).padStart(2, "0")}`;
      setBackupPath(`hragents-backup-${stamp}.hrbackup`);
    } catch (caught) {
      setBackupError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_settings")}</h1>
          <p>{t("settings_subtitle")}</p>
        </div>
        <div className="page-actions">
          <span className="pill"><Lock size={11} /> {t("settings_local_only")}</span>
        </div>
      </div>

      <nav
        aria-label={t("settings_jump_nav")}
        role="tablist"
        style={{
          position: "sticky",
          top: 0,
          zIndex: 20,
          display: "flex",
          flexWrap: "wrap",
          gap: 6,
          padding: "8px 0 10px",
          marginBottom: 8,
          background: "var(--surface-muted)",
        }}
      >
        {([
          ["general", t("settings_tab_general")],
          ["access", t("settings_tab_access")],
          ["provider", t("settings_provider")],
          ["email", t("settings_tab_email")],
          ["backup-audit", t("settings_tab_backup_audit")],
          ["data-tools", t("settings_tab_data_tools")],
        ] as const).map(([id, label]) => (
          <button
            key={id}
            role="tab"
            aria-selected={tab === id}
            className={tab === id ? "btn sm" : "btn ghost sm"}
            type="button"
            onClick={() => setTab(id)}
          >
            {id === "email" ? <Mail size={13} /> : null} {label}
          </button>
        ))}
      </nav>

      <div className={tab === "provider" || tab === "data-tools" || tab === "email" ? "grid" : "grid two-col"}>
        <div className="grid" style={{ alignContent: "start" }}>
      {tab === "general" && (<>
          <section className="card card-pad" id="settings-appearance">
            <div style={{ fontWeight: 620 }}>{t("settings_appearance")}</div>
            <div className="small muted" style={{ marginTop: 4 }}>
              {t("settings_appearance_hint")}
            </div>
            <div className="row" style={{ marginTop: 10, gap: 10, flexWrap: "wrap" }}>
              <Field label={t("settings_theme")}>
                <select value={theme} onChange={(event) => setTheme(event.target.value as typeof theme)}>
                  <option value="system">{t("settings_theme_system", { mode: resolved })}</option>
                  <option value="light">{t("settings_theme_light")}</option>
                  <option value="dark">{t("settings_theme_dark")}</option>
                </select>
              </Field>
              <Field label={t("settings_language")}>
                <select value={language} onChange={(event) => setLanguage(event.target.value as typeof language)}>
                  <option value="en">{t("settings_language_en")}</option>
                  <option value="id">{t("settings_language_id")}</option>
                </select>
              </Field>
            </div>
            <div className="small muted">
              {bahasaReview
                ? bahasaReviewCurrent
                  ? t("settings_i18n_reviewed", { name: bahasaReview.reviewer_name, date: bahasaReview.reviewed_on })
                  : t("settings_i18n_stale")
                : t("settings_i18n_pending")}
            </div>
          </section>
      </>)}

      {tab === "general" && (<>
          <section className="card" id="settings-company">
            <div className="card-head">
              <Building2 size={15} />
              <h2>{t("settings_company")}</h2>
              <button
                className="btn sm"
                style={{ marginLeft: "auto" }}
                disabled={!canAdminRole}
                title={!canAdminRole ? t("role_payroll_lane_note") : undefined}
                onClick={() => {
                  setLegalName(company.data?.legal_name ?? info.data?.company ?? "");
                  setCompanyNpwp(company.data?.npwp ?? "");
                  setCompanyAddress(company.data?.address ?? "");
                  setCompanyError(null);
                  setCompanyOpen(true);
                }}
              >
                {t("common_edit")}
              </button>
            </div>
            <div className="card-pad detail-grid">
              {company.isError || info.isError ? (
                <ErrorBox>
                  {errorMessage(company.error ?? info.error)}{" "}
                  <button
                    className="btn sm"
                    type="button"
                    onClick={() => {
                      void company.refetch();
                      void info.refetch();
                    }}
                  >
                    {t("retry")}
                  </button>
                </ErrorBox>
              ) : null}
              <Fact k={t("settings_legal_name")} v={company.data?.legal_name ?? info.data?.company ?? t("common_this_installation")} />
              <Fact k={t("settings_npwp")} v={company.data?.npwp ?? t("common_not_set")} />
              <Fact k={t("settings_address")} v={company.data?.address ?? t("common_not_set")} />
              <Fact k={t("settings_timezone")} v="Asia/Jakarta" />
              <Fact k={t("settings_currency")} v={t("settings_currency_value")} />
              <Fact k={t("settings_role_model")} v={t("settings_role_model_value")} />
            </div>
          </section>
      </>)}

      {tab === "data-tools" && (<>
          <EmployeeImportCard readOnly={readOnly} />
      </>)}

      {tab === "data-tools" && (<>
          <HolidayCard readOnly={readOnly} />
      </>)}

      {tab === "provider" && (<>
          <div id="settings-provider">
            <ProviderCard readOnly={readOnly} />
          </div>
      </>)}

      {tab === "email" && (<>
          <EmailCard readOnly={readOnly} />
          <MessagingCard readOnly={readOnly} />
          <PsychProviderCard readOnly={readOnly} />
      </>)}

      {tab === "data-tools" && (<>
          <AskRetentionCard readOnly={readOnly} />
      </>)}

      {tab === "access" && (<>
          <section className="card" id="settings-operators">
            <div className="card-head">
              <Users size={15} />
              <h2>{t("settings_operators")}</h2>
              <span className="sub">{t("settings_operators_sub")}</span>
              <button className="btn sm" style={{ marginLeft: "auto" }} onClick={() => setOperatorOpen(true)} disabled={!canAdminRole || (operators.data ?? []).filter((operator) => operator.active).length >= 3}>
                <Plus size={13} /> {t("settings_add_operator")}
              </button>
            </div>
            {operators.isLoading ? (
              <div className="card-pad small muted">{t("common_loading")}</div>
            ) : null}
            {operators.isError ? (
              <div className="card-pad">
                <ErrorBox>
                  {errorMessage(operators.error)}{" "}
                  <button className="btn sm" type="button" onClick={() => void operators.refetch()}>
                    {t("retry")}
                  </button>
                </ErrorBox>
              </div>
            ) : null}
            {(operators.data ?? []).map((operator) => (
              <div className="list-row" key={operator.id}>
                <span className="icon-box"><KeyRound size={15} /></span>
                <div className="grow">
                  <div className="title">{operator.display_name}</div>
                  <div className="meta">@{operator.username} · {operator.role}</div>
                </div>
                <StatusPill tone={operator.active ? "ok" : "bad"} label={operator.active ? t("people_status_active") : t("settings_disable")} />
                <span className="small faint">{formatDateTime(operator.created_at)}</span>
                {operator.id !== session.operator_id ? (
                  <button
                    className="btn ghost sm"
                    onClick={() => setRoleFor(operator)} disabled={!canAdminRole}
                  >
                    {t("settings_role_change")}
                  </button>
                ) : null}
                {operator.active ? (
                  <button
                    className="btn ghost sm"
                    onClick={() => setDisableFor(operator)} disabled={!canAdminRole}
                  >
                    {t("settings_disable")}
                  </button>
                ) : (
                  <>
                    <button
                      className="btn ghost sm"
                      onClick={() => setEnableFor(operator)} disabled={!canAdminRole}
                    >
                      {t("settings_enable")}
                    </button>
                    <button
                      className="btn ghost sm"
                      onClick={() => setRemoveWrapFor(operator)} disabled={!canAdminRole}
                      title={t("settings_remove_wrap_hint")}
                    >
                      {t("settings_remove_wrap")}
                    </button>
                  </>
                )}
              </div>
            ))}
            <div className="card-pad small muted">
              {t("settings_operators_note")}
            </div>
            {roleFor ? (
              <ChangeRoleDialog
                operator={roleFor}
                onClose={() => setRoleFor(null)}
                onDone={async () => {
                  setRoleFor(null);
                  await queryClient.invalidateQueries({ queryKey: ["operators"] });
                  toast.ok(t("ui_action_done"));
                }}
              />
            ) : null}
            {disableFor ? (
              <DisableOperatorDialog
                action="disable"
                operator={disableFor}
                sessionName={session.display_name}
                onClose={() => setDisableFor(null)}
                onDone={async () => {
                  setDisableFor(null);
                  await queryClient.invalidateQueries({ queryKey: ["operators"] });
                  toast.ok(t("ui_action_done"));
                }}
              />
            ) : null}
            {removeWrapFor ? (
              <DisableOperatorDialog
                action="remove_wrap"
                operator={removeWrapFor}
                sessionName={session.display_name}
                onClose={() => setRemoveWrapFor(null)}
                onDone={async () => {
                  setRemoveWrapFor(null);
                  await queryClient.invalidateQueries({ queryKey: ["operators"] });
                  toast.ok(t("ui_action_done"));
                }}
              />
            ) : null}
            {enableFor ? (
              <DisableOperatorDialog
                action="enable"
                operator={enableFor}
                sessionName={session.display_name}
                onClose={() => setEnableFor(null)}
                onDone={async () => {
                  setEnableFor(null);
                  await queryClient.invalidateQueries({ queryKey: ["operators"] });
                  toast.ok(t("ui_action_done"));
                }}
              />
            ) : null}
          </section>
      </>)}

      {tab === "backup-audit" && (<>
          <section className="card" id="settings-audit">
            <div className="card-head">
              <ShieldCheck size={15} />
              <h2>{t("settings_audit_chain")}</h2>
              <span className="sub">{t("settings_audit_sub")}</span>
            </div>
            <div className="card-pad grid" style={{ gap: 10 }}>
              <div className="row">
                <button className="btn" onClick={verify} disabled={busy}>
                  {t("settings_verify_chain")}
                </button>
                <span className="small faint">{t("settings_verify_hint")}</span>
              </div>
              {verifyResult ? (
                <div className="notice">
                  <CheckCircle2 size={15} />
                  <div>
                    {t("settings_verified_entries", { count: verifyResult.entries })}
                    <div className="mono" style={{ marginTop: 3 }}>
                      {t("settings_head_hash", { hash: verifyResult.head_hash?.slice(0, 24) ?? "" })}
                    </div>
                  </div>
                </div>
              ) : null}
              {verifyError ? <ErrorBox>{verifyError}</ErrorBox> : null}
              {anchor.isError ? (
                <ErrorBox>
                  {errorMessage(anchor.error)}{" "}
                  <button className="btn sm" type="button" onClick={() => void anchor.refetch()}>
                    {t("retry")}
                  </button>
                </ErrorBox>
              ) : null}
              <AnchorStatusCard
                status={anchor.data}
                username={currentUsername}
                onChanged={() => {
                  void queryClient.invalidateQueries({ queryKey: ["audit-anchor"] });
                  void queryClient.invalidateQueries({ queryKey: ["audit-recent"] });
                }}
              />
              {effects.isError ? (
                <ErrorBox>
                  {errorMessage(effects.error)}{" "}
                  <button className="btn sm" type="button" onClick={() => void effects.refetch()}>
                    {t("retry")}
                  </button>
                </ErrorBox>
              ) : null}
              {effects.data && effects.data.dead.length > 0 ? (
                <div className="notice">
                  <AlertTriangle size={15} />
                  <div>
                    <div>{t("settings_effects_dead", { count: effects.data.dead.length })}</div>
                    {effects.data.dead.slice(0, 5).map((effect) => (
                      <div className="row small mono" key={effect.id} style={{ marginTop: 4, gap: 8 }}>
                        <span>
                          {effect.kind} · {t("settings_effects_attempts", { count: effect.attempts })}
                          {effect.last_error ? ` — ${effect.last_error}` : ""}
                        </span>
                        <button
                          className="btn sm"
                          disabled={busy}
                          onClick={() =>
                            void (async () => {
                              setBusy(true);
                              try {
                                const done = await command<number>("retry_dead_letter_effect", {
                                  effect_id: effect.id,
                                });
                                toast.ok(t("settings_effects_retried", { count: done }));
                                await queryClient.invalidateQueries({ queryKey: ["effect-status"] });
                              } catch (caught) {
                                toast.error(errorMessage(caught));
                              } finally {
                                setBusy(false);
                              }
                            })()
                          }
                        >
                          {t("settings_effects_retry")}
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              ) : null}
              {effects.data && effects.data.pending > 0 ? (
                <div className="small muted">
                  {t("settings_effects_pending", { count: effects.data.pending })}
                </div>
              ) : null}
              <div className="row" style={{ gap: 8 }}>
                <input
                  value={diagnosticPath}
                  onChange={(event) => setDiagnosticPath(event.target.value)}
                  placeholder="hragents-diagnostics.json"
                  aria-label={t("settings_diagnostics_aria")}
                  style={{ flex: 1, height: 34, border: "1px solid var(--line)", borderRadius: 8, padding: "0 10px" }}
                />
                <button
                  className="btn sm"
                  disabled={busy}
                  onClick={() => void browseForPath(diagnosticPath, "json", "JSON", setDiagnosticPath)}
                  aria-label={t("settings_browse_path")}
                >
                  …
                </button>
                <button
                  className="btn sm"
                  disabled={busy || !diagnosticPath}
                  onClick={async () => {
                    setBusy(true);
                    setDiagnosticResult(null);
                    setDiagnosticError(null);
                    try {
                      const picked = await pickFreshPath(diagnosticPath, "json", "JSON");
                      if (!picked) return;
                      setDiagnosticPath(picked);
                      const size = await command<number>("export_diagnostics", { path: picked });
                      setDiagnosticResult(t("settings_diagnostics_wrote", { size: (size / 1024).toFixed(1), path: picked }));
                    } catch (caught) {
                      setDiagnosticError(message(caught));
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  {t("settings_diagnostics_export")}
                </button>
              </div>
              {diagnosticResult ? <div className="small muted" role="status">{diagnosticResult}</div> : null}
              {diagnosticError ? <ErrorBox>{diagnosticError}</ErrorBox> : null}
              <div className="row" style={{ gap: 8 }}>
                <input
                  value={exportPath}
                  onChange={(event) => setExportPath(event.target.value)}
                  placeholder="audit-export.json"
                  aria-label={t("settings_audit_export_aria")}
                  style={{ flex: 1, height: 34, border: "1px solid var(--line)", borderRadius: 8, padding: "0 10px" }}
                />
                <button
                  className="btn sm"
                  disabled={busy}
                  onClick={() => void browseForPath(exportPath, "json", "JSON", setExportPath)}
                  aria-label={t("settings_browse_path")}
                >
                  …
                </button>
                <button
                  className="btn sm"
                  disabled={busy || !exportPath}
                  onClick={async () => {
                    setBusy(true);
                    setExportResult(null);
                    setExportError(null);
                    try {
                      const picked = await pickFreshPath(exportPath, "json", "JSON");
                      if (!picked) return;
                      setExportPath(picked);
                      const size = await command<number>("export_audit", { path: picked, limit: null });
                      setExportResult(t("settings_audit_export_wrote", { size: (size / 1024).toFixed(1), path: picked }));
                    } catch (caught) {
                      setExportError(
                        errorMessage(caught),
                      );
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  {t("settings_audit_export")}
                </button>
              </div>
              {exportResult ? <div className="small muted" role="status">{exportResult}</div> : null}
              {exportError ? <ErrorBox>{exportError}</ErrorBox> : null}
              <div className="row" style={{ gap: 8 }}>
                <input
                  value={auditFilter}
                  onChange={(event) => {
                    setAuditFilter(event.target.value);
                    setAuditPage(0);
                  }}
                  placeholder={t("settings_audit_filter_placeholder")}
                  aria-label={t("settings_audit_filter_aria")}
                  style={{ flex: 1, height: 34, border: "1px solid var(--line)", borderRadius: 8, padding: "0 10px" }}
                />
                <span className="small faint">{t("settings_recent", { count: audit.data?.total ?? 0 })}</span>
              </div>
              <div
                tabIndex={0}
                aria-label={t("settings_recent_aria")}
                style={{ maxHeight: 260, overflow: "auto", border: "1px solid var(--line)", borderRadius: 8 }}
              >
                {(audit.data?.entries ?? []).map((entry) => (
                  <div className="list-row" key={entry.entry_id}>
                    <div className="grow">
                      <div className="title">{entry.action.replaceAll(".", " · ")}</div>
                      <div className="meta">
                        {entry.actor.display_name ?? entry.actor.actor_id} · {formatDateTime(entry.created_at)}
                      </div>
                    </div>
                    <span className="mono faint">{entry.entry_hash.slice(0, 12)}…</span>
                  </div>
                ))}
                {audit.isLoading ? (
                  <div className="card-pad small muted">{t("common_loading")}</div>
                ) : audit.isError ? (
                  <div className="card-pad">
                    <ErrorBox>
                      {errorMessage(audit.error)}{" "}
                      <button className="btn sm" type="button" onClick={() => void audit.refetch()}>
                        {t("retry")}
                      </button>
                    </ErrorBox>
                  </div>
                ) : (audit.data?.entries ?? []).length === 0 ? (
                  <div className="card-pad small muted">{t("settings_no_audit")}</div>
                ) : null}
              </div>
              {(audit.data?.total ?? 0) > AUDIT_PAGE_SIZE ? (
                <div className="row" style={{ gap: 8, alignItems: "center" }}>
                  <button
                    className="btn sm"
                    type="button"
                    disabled={auditPage <= 0 || audit.isFetching}
                    onClick={() => setAuditPage((page) => Math.max(0, page - 1))}
                  >
                    {t("settings_audit_prev")}
                  </button>
                  <span className="small faint">
                    {t("settings_audit_pager", {
                      page: auditPage + 1,
                      pages: Math.max(1, Math.ceil((audit.data?.total ?? 0) / AUDIT_PAGE_SIZE)),
                      total: audit.data?.total ?? 0,
                    })}
                  </span>
                  <button
                    className="btn sm"
                    type="button"
                    disabled={audit.isFetching || (auditPage + 1) * AUDIT_PAGE_SIZE >= (audit.data?.total ?? 0)}
                    onClick={() => setAuditPage((page) => page + 1)}
                  >
                    {t("settings_audit_next")}
                  </button>
                </div>
              ) : null}
              <div className="small muted">
                {t("settings_audit_note")}
              </div>
            </div>
          </section>
      </>)}

      {tab === "backup-audit" && (<>
          <section className="card" id="settings-backup">
            <div className="card-head">
              <HardDriveDownload size={15} />
              <h2>{t("settings_backup")}</h2>
              <span className="sub">{t("settings_backup_sub")}</span>
            </div>
            <div className="card-pad grid" style={{ gap: 10 }}>
              <Field label={t("settings_backup_path")} hint={isDesktop ? t("settings_backup_hint_desktop") : t("settings_backup_hint_browser")}>
                <div className="row" style={{ gap: 8 }}>
                  <input value={backupPath} onChange={(event) => setBackupPath(event.target.value)} style={{ flex: 1 }} />
                  <button
                    className="btn sm"
                    type="button"
                    disabled={busy}
                    onClick={() => void browseForPath(backupPath, "hrbackup", "HRAgents backup", setBackupPath)}
                    aria-label={t("settings_browse_path")}
                  >
                    …
                  </button>
                </div>
              </Field>
              <button className="btn" onClick={backup} disabled={busy || readOnly || !backupPath}>
                {t("settings_create_backup")}
              </button>
              {backupResult ? <div className="small muted" role="status">{backupResult}</div> : null}
              {backupError ? <ErrorBox>{backupError}</ErrorBox> : null}
              {backupHealth.isError ? (
                <ErrorBox>
                  {errorMessage(backupHealth.error)}{" "}
                  <button className="btn sm" type="button" onClick={() => void backupHealth.refetch()}>
                    {t("retry")}
                  </button>
                </ErrorBox>
              ) : null}
              {backupHealth.data?.last_success_at ? (
                <div className="small muted">
                  {t("settings_backup_last_ok", { when: formatDateTime(new Date(backupHealth.data.last_success_at).toISOString()) })}
                </div>
              ) : null}
              {backupHealth.data?.last_error ? (
                <div className="small" style={{ color: "var(--danger)" }}>
                  {t("settings_backup_last_error", {
                    when: backupHealth.data.last_error_at ? formatDateTime(new Date(backupHealth.data.last_error_at).toISOString()) : "—",
                    error: backupHealth.data.last_error,
                  })}
                </div>
              ) : null}
            </div>
          </section>
      </>)}

      {tab === "data-tools" && (<>
          <LegacyImportCard readOnly={readOnly} />
      </>)}
        </div>

        <aside className="grid" style={{ alignContent: "start" }}>
      {tab === "backup-audit" && (<>
          <section className="card">
            <div className="card-head">
              <Database size={15} />
              <h2>{t("settings_tables")}</h2>
              <span className="sub">{t("settings_tables_verified", { verified: verifiedRequired })} · {t("settings_tables_reviewed", { reviewed: reviewedRequired })}</span>
            </div>
            {tableReviews.isError ? (
              <div className="card-pad">
                <ErrorBox>
                  {errorMessage(tableReviews.error)}{" "}
                  <button className="btn sm" type="button" onClick={() => void tableReviews.refetch()}>
                    {t("retry")}
                  </button>
                </ErrorBox>
              </div>
            ) : null}
            {tables.isLoading ? (
              <div className="card-pad small muted">{t("common_loading")}</div>
            ) : tables.isError ? (
              <div className="card-pad">
                <ErrorBox>
                  {errorMessage(tables.error)}{" "}
                  <button className="btn sm" type="button" onClick={() => void tables.refetch()}>
                    {t("retry")}
                  </button>
                </ErrorBox>
              </div>
            ) : (tables.data ?? []).length === 0 ? (
              <div className="card-pad small muted">
                {t("settings_tables_empty")}
              </div>
            ) : (
              <table className="table">
                <thead>
                  <tr><th scope="col">{t("settings_table_kind")}</th><th scope="col">{t("common_effective")}</th><th scope="col">{t("common_status")}</th></tr>
                </thead>
                <tbody>
                  {(tables.data ?? []).map((table) => {
                    const review = tableReviews.data?.find((item) => item.subject_id === table.id);
                    return (
                      <tr key={table.id}>
                        <td>{table.kind.replaceAll("_", " ")}</td>
                        <td className="small">{table.effective_from}</td>
                        <td>
                          <div className="row" style={{ gap: 4, flexWrap: "wrap" }}>
                            <StatusPill tone={table.verified ? "ok" : "warn"} label={table.verified ? t("settings_verified") : t("settings_unverified")} />
                            <StatusPill tone={review?.reviewed ? "ok" : "warn"} label={review?.reviewed ? t("review_record") : t("review_pending")} />
                          </div>
                          {review?.reviewer_name ? <div className="faint small">{review.reviewer_name} · {review.reviewed_on}</div> : null}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
          </section>
      </>)}

      {tab === "access" && (<>
          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>{t("settings_security")}</div>
            <div className="grid" style={{ gap: 9, marginTop: 10 }}>
              <SecurityRow label={t("settings_security_local")} enabled />
              <SecurityRow label={t("settings_security_reauth")} enabled />
              <SecurityRow label={t("settings_security_no_payment")} enabled />
              <SecurityRow label={t("settings_security_no_logins")} enabled />
              <SecurityRow label={t("settings_security_no_telemetry")} enabled />
              <SecurityRow
                label={t("settings_security_sqlcipher")}
                enabled={isDesktop}
                note={isDesktop ? t("settings_on") : t("settings_browser_preview")}
              />
              <SecurityRow
                label={t("settings_security_documents")}
                enabled={isDesktop}
                note={isDesktop ? t("settings_chacha") : t("settings_browser_preview")}
              />
              <SecurityRow
                label={t("settings_security_vault")}
                enabled={isDesktop}
                note={isDesktop ? t("settings_argon") : t("settings_browser_preview")}
              />
            </div>
            <div className="notice" style={{ marginTop: 10 }}>
              <KeyRound size={15} />
              <div>
                {t("settings_encryption_notice")}
              </div>
            </div>
          </section>
      </>)}

      {tab === "access" && (<>
          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>{t("settings_recovery_key")}</div>
            <div className="small muted" style={{ marginTop: 4 }}>
              {t("settings_recovery_copy")}
            </div>
            <div className="row" style={{ marginTop: 10, gap: 8, flexWrap: "wrap" }}>
              <button className="btn sm" onClick={() => setRecoveryOpen(true)} disabled={!canAdminRole} title={!canAdminRole ? t("role_payroll_lane_note") : undefined}>
                <KeyRound size={13} /> {t("settings_manage_recovery")}
              </button>
              <button className="btn sm" onClick={() => setPasswordOpen(true)}>
                <Lock size={13} /> {t("settings_change_password")}
              </button>
            </div>
          </section>
      </>)}

      {tab === "general" && (<>
          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>{t("settings_updates")}</div>
            <div className="small muted" style={{ marginTop: 4 }}>
              {t("settings_updates_hint")}
            </div>
            <UpdateChecker version={info.data?.version ?? null} />
          </section>
      </>)}

      {tab === "general" && (<>
          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>{t("settings_session")}</div>
            <div className="small muted" style={{ marginTop: 6 }}>
              {session.display_name} · {session.role}
            </div>
            <div className="small faint" style={{ marginTop: 3 }}>
              {t("settings_signed_in", { date: formatDateTime(session.started_at) })}
            </div>
            <div className="small faint">
              {t("settings_reauth_fresh", { value: session.reauth_fresh ? t("common_yes") : t("common_no") })}
            </div>
            {idle.isError ? (
              <ErrorBox>
                {errorMessage(idle.error)}{" "}
                <button className="btn sm" type="button" onClick={() => void idle.refetch()}>
                  {t("retry")}
                </button>
              </ErrorBox>
            ) : null}
            <form onSubmit={saveIdle} className="row" style={{ marginTop: 10, gap: 8, alignItems: "end" }}>
              <Field label={t("settings_auto_lock")} hint={t("settings_auto_lock_hint")}>
                <input
                  type="number"
                  min={1}
                  max={120}
                  value={idleMinutes}
                  disabled={idleBusy || readOnly || idle.isLoading}
                  onChange={(event) => setIdleMinutes(Number(event.target.value))}
                />
              </Field>
              <Field label={t("offboarding_confirm_password")}>
                <PasswordField value={idlePassword} onChange={setIdlePassword} autoComplete="current-password" />
              </Field>
              <button className="btn sm" type="submit" disabled={idleBusy || readOnly || !idlePassword}>
                <Lock size={13} /> {t("common_save")}
              </button>
            </form>
            {idleError ? <ErrorBox>{idleError}</ErrorBox> : null}
            <div className="small faint" style={{ marginTop: 6 }}>
              {t("settings_auto_lock_note")}
            </div>
            <div style={{ marginTop: 16 }}>
              <div style={{ fontWeight: 620 }}>{t("settings_workweek")}</div>
              <div className="small muted" style={{ marginTop: 4 }}>
                {t("settings_workweek_hint")}
              </div>
              {workweek.isError ? (
                <ErrorBox>
                  {errorMessage(workweek.error)}{" "}
                  <button className="btn sm" type="button" onClick={() => void workweek.refetch()}>
                    {t("retry")}
                  </button>
                </ErrorBox>
              ) : null}
              <form onSubmit={saveWorkweek} className="grid" style={{ marginTop: 10, gap: 10 }}>
                <div className="weekday-picker" role="group" aria-label={t("settings_workweek")}>
                  {WEEKDAY_OPTIONS.map((day) => {
                    const active = workweekMask != null && (workweekMask & (1 << day.bit)) !== 0;
                    return (
                      <button
                        key={day.key}
                        type="button"
                        className={`weekday-toggle ${active ? "active" : ""}`}
                        aria-pressed={active}
                        disabled={workweekBusy || readOnly || workweekMask == null}
                        onClick={() => {
                          setWorkweekMask((current) => (current == null ? current : current ^ (1 << day.bit)));
                          setWorkweekSaved(false);
                        }}
                      >
                        <Check size={12} aria-hidden="true" style={{ opacity: active ? 1 : 0.25 }} />
                        {t(day.key)}
                      </button>
                    );
                  })}
                </div>
                <div className="row" style={{ gap: 8, alignItems: "end", flexWrap: "wrap" }}>
                  <Field label={t("offboarding_confirm_password")}>
                    <PasswordField value={workweekPassword} onChange={setWorkweekPassword} autoComplete="current-password" />
                  </Field>
                  <button className="btn sm" type="submit" disabled={workweekBusy || readOnly || !workweekPassword || workweekMask == null || workweekMask === 0}>
                    <Lock size={13} /> {t("common_save")}
                  </button>
                </div>
              </form>
              {workweekError ? <ErrorBox>{workweekError}</ErrorBox> : null}
              {workweekSaved ? <div className="small muted" style={{ marginTop: 6 }}>{t("ui_saved")}</div> : null}
            </div>
            <StaySignedIn />
          </section>
      </>)}
        </aside>
      </div>

      {tab === "backup-audit" && (<>
      <div className="page-head" style={{ marginTop: 26 }}>
        <div>
          <h1 style={{ fontSize: 20 }}>{t("settings_compliance")}</h1>
          <p>{t("settings_compliance_sub")}</p>
        </div>
      </div>
      {complianceError ? <ErrorBox>{complianceError}</ErrorBox> : null}
      <div id="settings-compliance">
        <ComplianceSection onError={setComplianceError} session={session} />
      </div>
      </>)}
      {companyOpen ? (
        <Modal
          title={t("settings_company_title")}
          subtitle={t("settings_company_subtitle")}
          onClose={() => setCompanyOpen(false)}
          footer={
            <>
              <button className="btn" type="button" onClick={() => setCompanyOpen(false)}>{t("cancel")}</button>
              <button className="btn primary" form="company-form" type="submit" disabled={companyBusy || legalName.trim().length < 2}>
                {companyBusy ? t("common_saving") : t("settings_save_company")}
              </button>
            </>
          }
        >
          <form
            id="company-form"
            className="grid"
            style={{ gap: 10 }}
            onSubmit={async (event) => {
              event.preventDefault();
              if (!canAdminRole) return;
              setCompanyBusy(true);
              setCompanyError(null);
              try {
                await command("update_company", {
                  legal_name: legalName.trim(),
                  npwp: companyNpwp.trim() || null,
                  address: companyAddress.trim() || null,
                });
                setCompanyOpen(false);
                toast.ok(t("ui_saved"));
                await Promise.all([
                  queryClient.invalidateQueries({ queryKey: ["company-profile"] }),
                  queryClient.invalidateQueries({ queryKey: ["app-info"] }),
                ]);
              } catch (caught) {
                setCompanyError(message(caught));
              } finally {
                setCompanyBusy(false);
              }
            }}
          >
            <Field label={t("settings_legal_name")}>
              <input value={legalName} onChange={(event) => setLegalName(event.target.value)} required autoFocus />
            </Field>
            <Field label={t("settings_npwp")}>
              <input value={companyNpwp} onChange={(event) => setCompanyNpwp(event.target.value)} />
            </Field>
            <Field label={t("settings_address")}>
              <textarea value={companyAddress} onChange={(event) => setCompanyAddress(event.target.value)} />
            </Field>
            {companyError ? <ErrorBox>{companyError}</ErrorBox> : null}
          </form>
        </Modal>
      ) : null}
      {recoveryOpen ? <RecoveryKeyModal onClose={() => setRecoveryOpen(false)} /> : null}
      {passwordOpen ? <ChangePasswordModal onClose={() => setPasswordOpen(false)} /> : null}
      {operatorOpen ? (
        <AddOperatorModal
          onClose={() => setOperatorOpen(false)}
          onCreated={async () => {
            setOperatorOpen(false);
            await queryClient.invalidateQueries({ queryKey: ["operators"] });
          }}
        />
      ) : null}
    </>
  );
}

function ChangeRoleDialog({
  operator,
  onClose,
  onDone,
}: {
  operator: OperatorView;
  onClose: () => void;
  onDone: () => Promise<void>;
}) {
  const t = useT();
  const [role, setRole] = useState(operator.role);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("set_operator_role", {
        operator_id: operator.id,
        role,
        current_password: password,
      });
      await onDone();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("settings_role_change_title")}
      subtitle={t("settings_role_change_prompt", { name: operator.display_name, username: operator.username })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>{t("cancel")}</button>
          <button className="btn primary" form="change-role-form" type="submit" disabled={busy || !password || role === operator.role}>
            {busy ? t("common_saving") : t("settings_role_change")}
          </button>
        </>
      }
    >
      <form id="change-role-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("settings_role")}>
          <select value={role} onChange={(event) => setRole(event.target.value as OperatorView["role"])}>
            <option value="hr_operator">{t("role_hr_operator")}</option>
            <option value="hr_admin">{t("role_hr_admin")}</option>
            <option value="payroll_preparer">{t("role_payroll_preparer")}</option>
            <option value="payroll_approver">{t("role_payroll_approver")}</option>
            <option value="read_only_auditor">{t("role_read_only_auditor")}</option>
          </select>
        </Field>
        <Field label={t("settings_your_password")} hint={t("settings_your_password_hint")}>
          <PasswordField value={password} onChange={setPassword} autoFocus autoComplete="current-password" />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function AskRetentionCard({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [days, setDays] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const current = useQuery({
    queryKey: ["ask-retention"],
    queryFn: () => command<number | null>("setting_get", { key: "ask.retention_days" }),
  });
  // Adopt the saved value exactly once: refetches must never clobber an
  // unsaved edit (the messaging/psych card pattern).
  const adopted = useRef(false);
  useEffect(() => {
    if (adopted.current || current.data == null) return;
    adopted.current = true;
    setDays(String(current.data));
  }, [current.data]);

  async function submit(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    const parsed = Number(days);
    if (!Number.isInteger(parsed) || parsed < 1 || parsed > 3650) {
      setError(t("settings_ask_retention_hint"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await command("set_ask_retention_days", { days: parsed, password });
      setPassword("");
      await queryClient.invalidateQueries({ queryKey: ["ask-retention"] });
      toast.ok(t("ui_action_done"));
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  if (current.isLoading) {
    return (
      <section className="card" id="settings-ask-retention" aria-busy="true">
        <div className="card-head">
          <ShieldCheck size={15} />
          <h2>{t("settings_ask_retention")}</h2>
          <span className="sub">{t("settings_ask_retention_hint")}</span>
        </div>
        <div className="card-pad small muted">{t("common_loading")}</div>
      </section>
    );
  }

  return (
    <section className="card" id="settings-ask-retention">
      <div className="card-head">
        <ShieldCheck size={15} />
        <h2>{t("settings_ask_retention")}</h2>
        <span className="sub">{t("settings_ask_retention_hint")}</span>
      </div>
      <div className="card-pad">
        {current.isError ? (
          <ErrorBox>
            {errorMessage(current.error)}{" "}
            <button className="btn sm" type="button" onClick={() => void current.refetch()}>
              {t("retry")}
            </button>
          </ErrorBox>
        ) : null}
        <form onSubmit={submit} className="grid" style={{ gap: 10, maxWidth: 420 }}>
          <Field label={t("settings_ask_retention_days")}>
            <input
              type="number"
              min={1}
              max={3650}
              value={days}
              onChange={(event) => setDays(event.target.value)}
              disabled={readOnly || current.isError}
              required
            />
          </Field>
          <Field label={t("settings_your_password")} hint={t("settings_your_password_hint")}>
            <PasswordField value={password} onChange={setPassword} autoComplete="current-password" />
          </Field>
          {error ? <ErrorBox>{error}</ErrorBox> : null}
          <div>
            <button className="btn primary" type="submit" disabled={busy || !password || !days || readOnly}>
              {busy ? t("common_saving") : t("common_save_changes")}
            </button>
          </div>
        </form>
      </div>
    </section>
  );
}

function DisableOperatorDialog({
  action,
  operator,
  sessionName,
  onClose,
  onDone,
}: {
  action: "disable" | "enable" | "remove_wrap";
  operator: OperatorView;
  sessionName: string;
  onClose: () => void;
  onDone: () => Promise<void>;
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
      await command(
        action === "disable"
          ? "disable_operator"
          : action === "enable"
            ? "enable_operator"
            : "remove_operator_vault_wrap",
        { operator_id: operator.id, current_password: password },
      );
      await onDone();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const titleKey =
    action === "disable"
      ? "settings_disable_operator_title"
      : action === "enable"
        ? "settings_enable_operator_title"
        : "settings_remove_wrap_title";
  const promptKey =
    action === "disable"
      ? "settings_disable_operator_prompt"
      : action === "enable"
        ? "settings_enable_operator_prompt"
        : "settings_remove_wrap_prompt";
  return (
    <Modal
      title={t(titleKey)}
      subtitle={t(promptKey, { name: sessionName, username: operator.username })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>{t("cancel")}</button>
          <button className={action === "enable" ? "btn primary" : "btn danger"} form="disable-operator-form" type="submit" disabled={busy || !password}>
            {busy
              ? t("common_saving")
              : t(action === "disable" ? "settings_disable" : action === "enable" ? "settings_enable" : "settings_remove_wrap")}
          </button>
        </>
      }
    >
      <form id="disable-operator-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("offboarding_confirm_password")}>
          <PasswordField value={password} onChange={setPassword} autoFocus autoComplete="current-password" />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function HolidayCard({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [date, setDate] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [removeFor, setRemoveFor] = useState<PublicHoliday | null>(null);
  const holidays = useQuery({
    queryKey: ["public-holidays"],
    queryFn: () => command<PublicHoliday[]>("public_holidays"),
  });

  async function add(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    if (!date || !name.trim()) return;
    setBusy(true);
    setError(null);
    try {
      await command("add_public_holiday", { date, name });
      setDate("");
      setName("");
      toast.ok(t("ui_created"));
      await queryClient.invalidateQueries({ queryKey: ["public-holidays"] });
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function remove(holiday: PublicHoliday) {
    if (readOnly) return;
    setBusy(true);
    setError(null);
    try {
      await command("remove_public_holiday", { date: holiday.date });
      toast.ok(t("ui_deleted"));
      await queryClient.invalidateQueries({ queryKey: ["public-holidays"] });
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card">
      <div className="card-head">
        <Building2 size={15} />
        <h2>{t("settings_holidays")}</h2>
        <span className="sub">{t("settings_holidays_sub")}</span>
      </div>
      <div className="card-pad grid" style={{ gap: 10 }}>
        <QueryState
          isLoading={holidays.isLoading}
          isError={holidays.isError}
          error={holidays.error}
          onRetry={() => void holidays.refetch()}
          empty={(holidays.data ?? []).length === 0}
          emptyTitle={t("settings_no_holidays")}
        >
          {(holidays.data ?? []).map((holiday) => (
            <div className="list-row" key={holiday.date}>
              <div className="grow">
                <div className="title">{holiday.name}</div>
                <div className="meta">{holiday.date}</div>
              </div>
              <button
                className="btn ghost sm"
                onClick={() => setRemoveFor(holiday)}
                disabled={busy || readOnly}
                title={readOnly ? t("role_readonly_note") : undefined}
              >
                {t("common_remove")}
              </button>
            </div>
          ))}
        </QueryState>
        <form className="row" style={{ gap: 8, flexWrap: "wrap" }} onSubmit={add}>
          <input type="date" value={date} onChange={(event) => setDate(event.target.value)} aria-label={t("settings_holiday_date_aria")} required disabled={readOnly} />
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder={t("settings_holiday_name")}
            aria-label={t("settings_holiday_name")}
            style={{ flex: 1, minWidth: 180 }}
            required
            disabled={readOnly}
          />
          <button className="btn sm" type="submit" disabled={busy || !date || !name.trim() || readOnly}>
            {t("settings_add_holiday")}
          </button>
        </form>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </div>
      {removeFor ? (
        <ConfirmDialog
          title={t("settings_holiday_remove_title")}
          body={t("settings_holiday_remove_body", { name: removeFor.name, date: removeFor.date })}
          confirmLabel={t("common_remove")}
          danger
          busy={busy}
          onClose={() => setRemoveFor(null)}
          onConfirm={() => {
            const holiday = removeFor;
            setRemoveFor(null);
            void remove(holiday);
          }}
        />
      ) : null}
    </section>
  );
}

function ProviderCard({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const queryClient = useQueryClient();
  const [presetId, setPresetId] = useState("opencode_go");
  const [apiKey, setApiKey] = useState("");
  const [providerPassword, setProviderPassword] = useState("");
  const [models, setModels] = useState<string[]>([]);
  const [fallbackModels, setFallbackModels] = useState<string[]>([]);
  const [model, setModel] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [consent, setConsent] = useState(false);
  const [fetching, setFetching] = useState(false);
  const [fetched, setFetched] = useState(false);
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const config = useQuery({
    queryKey: ["provider-config"],
    queryFn: () => command<ProviderConfigView | null>("provider_config"),
  });
  const lastCheck = useQuery({
    queryKey: ["provider-last-check"],
    queryFn: () => command<ProviderCheckView | null>("provider_last_check"),
  });
  const presets = useQuery({
    queryKey: ["provider-presets"],
    queryFn: () => command<ProviderPreset[]>("provider_presets"),
  });

  // The custom (OpenAI-compatible) preset is a real, supported backend
  // path: it must be selectable, and a saved custom config must round-trip.
  const presetList = useMemo(() => presets.data ?? [], [presets.data]);
  const preset = presetList.find((item) => item.id === presetId) ?? presetList[0];
  const backendProvider = preset?.provider ?? "opencode_go";
  const isCustom = backendProvider === "openai_compatible";
  const savedKey = config.data?.has_key ?? false;

  // Adopt the saved configuration exactly once, when it (and the preset
  // list) first arrives. Re-adopting on every render reverted each edit
  // back to the saved values, making existing configs uneditable.
  // Consent is deliberately NOT adopted: sending HR data to a provider
  // needs a fresh, explicit attestation on every save.
  const adoptedConfig = useRef(false);
  useEffect(() => {
    if (adoptedConfig.current) return;
    const value = config.data;
    if (!value || presetList.length === 0) return;
    const match =
      presetList.find(
        (item) =>
          item.provider === value.provider &&
          (item.provider !== "openai_compatible" || (item.base_url ?? null) === (value.base_url ?? null)),
      ) ??
      (value.provider === "openai_compatible"
        ? presetList.find((item) => item.provider === "openai_compatible")
        : undefined) ??
      presetList.find((item) => item.provider === value.provider);
    if (match) setPresetId(match.id);
    setModel(value.model);
    setBaseUrl(value.base_url ?? "");
    adoptedConfig.current = true;
  }, [config.data, presetList]);

  const fetchSeq = useRef(0);

  function pickPreset(id: string) {
    fetchSeq.current += 1;
    setPresetId(id);
    setModels([]);
    setFallbackModels([]);
    setFetched(false);
    setConsent(false);
    setError(null);
    const next = presetList.find((item) => item.id === id);
    if (next) {
      setModel(next.default_model);
      if (next.provider !== "openai_compatible") setBaseUrl("");
    }
  }

  async function fetchModels(keyOverride?: string) {
    if (!preset) return;
    const key = (keyOverride ?? apiKey).trim();
    if (!key && !savedKey) return;
    if (isCustom && !baseUrl.trim()) return;
    // Sequence guard: a slow fetch for a previous preset/key/base must
    // never overwrite the state of the current selection.
    const seq = ++fetchSeq.current;
    setFetching(true);
    setError(null);
    try {
      const list = await command<string[]>("list_provider_models", {
        provider: backendProvider,
        api_key: key,
        base_url: isCustom ? baseUrl || null : null,
      });
      if (seq !== fetchSeq.current) return;
      setModels(list);
      setFallbackModels([]);
      setFetched(true);
      if (list.length > 0 && !list.includes(model)) { setModel(list[0]); setConsent(false); }
    } catch (caught) {
      if (seq !== fetchSeq.current) return;
      // Fall back to the curated list so setup never dead-ends offline.
      const fallbacks = preset.fallback_models ?? [];
      setModels([]);
      setFallbackModels(fallbacks);
      setFetched(true);
      if (fallbacks.length > 0 && !fallbacks.includes(model)) { setModel(fallbacks[0]); setConsent(false); }
      setError(message(caught));
    } finally {
      if (seq === fetchSeq.current) setFetching(false);
    }
  }

  // Models load themselves: debounced after the key is pasted, immediately
  // when the provider changes and a sealed key is already saved.
  useEffect(() => {
    if (!preset) return;
    const key = apiKey.trim();
    if (!key && !savedKey) {
      setModels([]);
      setFallbackModels([]);
      setFetched(false);
      return;
    }
    if (isCustom && !baseUrl.trim()) return;
    const wait = key ? 800 : 0;
    const timer = setTimeout(() => {
      void fetchModels(key);
    }, wait);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [preset?.id, apiKey, baseUrl, savedKey, Boolean(config.data)]);

  async function save(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      // Changing where Ask prompts go needs a fresh sign-in. When the
      // operator just signed in the backend window is still open and the
      // password field can stay blank; otherwise it reauthenticates first.
      if (providerPassword.trim()) {
        await command("reauth", { password: providerPassword });
      }
      await command("set_provider_config", {
        request: {
          provider: backendProvider,
          model,
          base_url: isCustom ? baseUrl || null : null,
          api_key: apiKey || null,
          consent,
        },
      });
      setApiKey("");
      setProviderPassword("");
      // The attestation covers exactly what was just saved; the next save
      // (even to the same destination) needs it fresh again.
      setConsent(false);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["provider-config"] }),
        queryClient.invalidateQueries({ queryKey: ["provider-last-check"] }),
      ]);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const [confirmDisable, setConfirmDisable] = useState(false);

  async function clearProvider() {
    if (readOnly) return;
    setBusy(true);
    setError(null);
    try {
      if (providerPassword.trim()) {
        await command("reauth", { password: providerPassword });
      }
      await command("set_provider_config", { request: null });
      setApiKey("");
      setProviderPassword("");
      setModels([]);
      setFetched(false);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["provider-config"] }),
        queryClient.invalidateQueries({ queryKey: ["provider-last-check"] }),
      ]);
      setConfirmDisable(false);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function testConnection() {
    setTesting(true);
    setError(null);
    try {
      await command<ProviderCheckView>("test_provider_connection");
      await queryClient.invalidateQueries({ queryKey: ["provider-last-check"] });
    } catch (caught) {
      setError(message(caught));
    } finally {
      setTesting(false);
    }
  }

  const modelOptions = models.length > 0 ? models : fallbackModels;
  const canSave = Boolean(preset) && Boolean(model) && consent && (apiKey.trim() !== "" || savedKey);

  // Show the editable form only after the saved config and presets have
  // loaded, so the one-time adoption effect can never overwrite values
  // typed before it ran (the messaging/psych card pattern).
  if (config.isLoading || presets.isLoading) {
    return (
      <section className="card" aria-busy="true">
        <div className="card-head">
          <ShieldCheck size={15} />
          <h2>{t("settings_provider")}</h2>
          <span className="sub">{t("settings_provider_sub")}</span>
        </div>
        <div className="card-pad small muted">{t("common_loading")}</div>
      </section>
    );
  }

  return (
    <section className="card">
      <div className="card-head">
        <ShieldCheck size={15} />
        <h2>{t("settings_provider")}</h2>
        <span className="sub">{t("settings_provider_sub")}</span>
      </div>
      <div className="card-pad grid" style={{ gap: 10 }}>
        {config.isError || presets.isError || lastCheck.isError ? (
          <ErrorBox>
            {errorMessage(config.error ?? presets.error ?? lastCheck.error)}{" "}
            <button
              className="btn sm"
              type="button"
              onClick={() => {
                void config.refetch();
                void presets.refetch();
                void lastCheck.refetch();
              }}
            >
              {t("retry")}
            </button>
          </ErrorBox>
        ) : null}
        <div className="small muted">
          {t("settings_provider_current", {
            value: config.data
              ? `${config.data.provider} · ${config.data.model}`
              : t("settings_provider_offline"),
          })}
        </div>
        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
          <StatusPill tone={config.data ? "ok" : "neutral"} label={config.data ? t("settings_configured") : t("settings_offline")} />
          {lastCheck.data ? (
            <StatusPill tone={lastCheck.data.ok ? "ok" : "bad"} label={t("settings_last_check", { code: lastCheck.data.code })} />
          ) : null}
        </div>
        {lastCheck.data ? (
          <div className="small muted">
            {t("settings_checked", { date: formatDateTime(lastCheck.data.checked_at), ms: lastCheck.data.latency_ms, message: lastCheck.data.message })}
          </div>
        ) : null}

        <div className="small" style={{ fontWeight: 620 }}>{t("settings_provider_step1")}</div>
        <div className="grid" style={{ gap: 8 }}>
          {presetList.map((item) => (
            <button
              key={item.id}
              type="button"
              className="list-row"
              style={{
                width: "100%",
                textAlign: "left",
                cursor: "pointer",
                borderRadius: 8,
                border: item.id === preset?.id ? "1px solid var(--accent-ink)" : undefined,
                background: item.id === preset?.id ? "var(--row-hover)" : "transparent",
              }}
              onClick={() => pickPreset(item.id)}
              aria-pressed={item.id === preset?.id}
            >
              <span className="grow">
                <span style={{ fontWeight: 600, display: "block" }}>{item.label}</span>
                <span className="small faint">{item.description}</span>
              </span>
            </button>
          ))}
        </div>

        {preset ? (
          <form onSubmit={save} className="grid" style={{ gap: 10 }}>
            <div className="small" style={{ fontWeight: 620 }}>{t("settings_provider_step2")}</div>
            {isCustom ? (
              <Field label={t("settings_base_url")} hint={t("settings_base_url_hint")}>
                <input
                  value={baseUrl}
                  onChange={(event) => { setBaseUrl(event.target.value); setFetched(false); setConsent(false); }}
                  placeholder="https://api.example.com/v1"
                />
              </Field>
            ) : null}
            <Field label={t("settings_api_key")} hint={savedKey ? t("settings_api_key_saved") : t("settings_api_key_hint")}>
              <PasswordField
                value={apiKey}
                onChange={(value) => { setApiKey(value); setFetched(false); setConsent(false); }}
                placeholder={preset.key_hint}
              />
            </Field>
            <Field label={t("settings_provider_reauth")} hint={t("settings_provider_reauth_hint")}>
              <PasswordField
                value={providerPassword}
                onChange={(value) => setProviderPassword(value)}
                placeholder=""
              />
            </Field>
            <label className="row small" style={{ gap: 8, alignItems: "flex-start", cursor: "pointer" }}>
              <input
                type="checkbox"
                checked={consent}
                onChange={(event) => setConsent(event.target.checked)}
                style={{ marginTop: 3 }}
              />
              <span>{t("settings_consent")}</span>
            </label>
            {modelOptions.length > 0 ? (
              <Field label={t("settings_model_live")} hint={fetching ? t("settings_fetching") : undefined}>
                <select value={model} onChange={(event) => { setModel(event.target.value); setConsent(false); }} disabled={fetching}>
                  {modelOptions.map((name) => (
                    <option key={name} value={name}>{name}</option>
                  ))}
                </select>
              </Field>
            ) : (
              <Field label={t("settings_model")} hint={fetching ? t("settings_fetching") : fetched ? t("settings_fetch_hint") : undefined}>
                <input
                  value={model}
                  onChange={(event) => { setModel(event.target.value); setConsent(false); }}
                  placeholder={fetching ? t("settings_fetching") : preset.default_model}
                  required
                  disabled={fetching}
                />
              </Field>
            )}
            {error ? <ErrorBox>{error}</ErrorBox> : null}
            <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
              <button
                className="btn sm"
                type="submit"
                disabled={busy || !canSave || readOnly}
                title={readOnly ? t("role_readonly_note") : undefined}
              >
                {t("settings_save_provider")}
              </button>
              <button className="btn ghost sm" type="button" onClick={testConnection} disabled={testing || !config.data}>
                {testing ? t("settings_testing") : t("settings_test_connection")}
              </button>
              {config.data ? (
                <button className="btn ghost sm" type="button" onClick={() => setConfirmDisable(true)} disabled={busy || readOnly}>
                  {t("settings_disable_provider")}
                </button>
              ) : null}
            </div>
          </form>
        ) : null}
      </div>
      {confirmDisable ? (
        <ConfirmDialog
          title={t("settings_disable_provider")}
          body={t("settings_disable_provider_body")}
          confirmLabel={t("settings_disable_provider")}
          danger
          busy={busy}
          onConfirm={() => void clearProvider()}
          onClose={() => setConfirmDisable(false)}
        />
      ) : null}
    </section>
  );
}

function LegacyImportCard({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const queryClient = useQueryClient();
  const [preview, setPreview] = useState<ImportOutcome | null>(null);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<ImportOutcome | null>(null);

  async function pick() {
    if (readOnly) return;
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      const outcome = await command<ImportOutcome | null>("legacy_import_pick");
      setPreview(outcome);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function commit(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const outcome = await command<ImportOutcome>("legacy_import_commit", { password });
      setResult(outcome);
      setPreview(null);
      setPassword("");
      await queryClient.invalidateQueries();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card">
      <div className="card-head">
        <Database size={15} />
        <h2>{t("settings_legacy")}</h2>
        <span className="sub">{t("settings_legacy_sub")}</span>
      </div>
      <div className="card-pad grid" style={{ gap: 10 }}>
        <div className="small muted">
          {t("settings_legacy_body")}
        </div>
        <button className="btn sm" type="button" onClick={pick} disabled={busy || !isDesktop || readOnly}>
          {t("settings_choose_export")}
        </button>
        {!isDesktop ? <div className="small faint">{t("settings_file_picking")}</div> : null}
        {preview ? (
          <form onSubmit={commit} className="grid" style={{ gap: 10 }}>
            <div className="small">
              {t("settings_ready_import", { count: preview.tables.reduce((sum, table) => sum + table.inserted, 0), skipped: preview.skipped_tables.length })}
            </div>
            {preview.tables.map((table) => (
              <div key={table.table} className="small muted">
                {t("settings_table_import", { table: table.table, inserted: table.inserted, skipped: table.skipped })}
                {table.errors.length > 0 ? ` — ${table.errors.join("; ")}` : ""}
              </div>
            ))}
            <Field label={t("settings_current_password")} hint={t("settings_password_write_hint")}>
              <PasswordField value={password} onChange={setPassword} />
            </Field>
            <button className="btn primary sm" type="submit" disabled={busy || !password}>
              {busy ? t("settings_importing") : t("settings_import_export")}
            </button>
          </form>
        ) : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {result ? (
          <div className="notice">
            <CheckCircle2 size={15} />
            <div>
              {result.committed ? t("settings_import_committed") : t("settings_import_errors")}
              {result.already_imported ? t("settings_already_imported") : ""}
            </div>
          </div>
        ) : null}
      </div>
    </section>
  );
}

function Fact({ k, v }: { k: string; v: string }) {  return (
    <div className="fact">
      <div className="k">{k}</div>
      <div className="v">{v}</div>
    </div>
  );
}

function StaySignedIn() {
  const t = useT();
  const queryClient = useQueryClient();
  const status = useQuery({
    queryKey: ["stay-signed-in"],
    queryFn: () =>
      command<{ enabled: boolean; expires_at_ms: number | null; window_days: number }>(
        "stay_signed_in",
      ),
  });
  const [open, setOpen] = useState(false);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const enabled = status.data?.enabled ?? false;
  const until =
    status.data?.expires_at_ms != null
      ? formatDateTime(new Date(status.data.expires_at_ms).toISOString())
      : null;

  async function apply(next: boolean) {
    setBusy(true);
    setError(null);
    try {
      await command("set_stay_signed_in", { enabled: next, password });
      await queryClient.invalidateQueries({ queryKey: ["stay-signed-in"] });
      setOpen(false);
      setPassword("");
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div style={{ marginTop: 14, paddingTop: 12, borderTop: "1px solid var(--line)" }}>
      <div className="row" style={{ justifyContent: "space-between", gap: 10 }}>
        <div style={{ minWidth: 0 }}>
          <div style={{ fontWeight: 600, fontSize: 12.5 }}>{t("settings_stay_signed_in")}</div>
          <div className="small muted" style={{ marginTop: 2 }}>
            {enabled && until
              ? t("settings_stay_signed_in_until", { date: until })
              : t("settings_stay_signed_in_hint", { days: status.data?.window_days ?? 90 })}
          </div>
        </div>
        <button className="btn sm" type="button" onClick={() => setOpen(true)} disabled={status.isLoading || status.isError}>
          {enabled ? t("settings_stay_signed_in_disable") : t("settings_stay_signed_in_enable")}
        </button>
      </div>
      {status.isError ? (
        <ErrorBox>
          {errorMessage(status.error)}{" "}
          <button className="btn sm" type="button" onClick={() => void status.refetch()}>
            {t("retry")}
          </button>
        </ErrorBox>
      ) : null}
      {enabled ? (
        <div className="small faint" style={{ marginTop: 6 }}>
          {t("settings_stay_signed_in_note")}
        </div>
      ) : null}
      {open ? (
        <Modal
          title={enabled ? t("settings_stay_signed_in_disable") : t("settings_stay_signed_in_enable")}
          subtitle={t("settings_stay_signed_in_subtitle", { days: status.data?.window_days ?? 90 })}
          onClose={() => {
            setOpen(false);
            setPassword("");
            setError(null);
          }}
          footer={
            <>
              <button className="btn" type="button" onClick={() => setOpen(false)}>{t("cancel")}</button>
              <button
                className="btn primary"
                type="button"
                disabled={busy || !password}
                onClick={() => void apply(!enabled)}
              >
                {busy ? t("common_saving") : enabled ? t("settings_stay_signed_in_disable") : t("settings_stay_signed_in_enable")}
              </button>
            </>
          }
        >
          <div className="grid" style={{ gap: 12 }}>
            <div className="notice">
              <ShieldCheck size={15} />
              <div>{t("settings_stay_signed_in_disclosure")}</div>
            </div>
            <Field label={t("offboarding_confirm_password")}>
              <PasswordField value={password} onChange={setPassword} autoFocus autoComplete="current-password" />
            </Field>
            {error ? <ErrorBox>{error}</ErrorBox> : null}
          </div>
        </Modal>
      ) : null}
    </div>
  );
}

function UpdateChecker({ version }: { version: string | null }) {
  const t = useT();
  const update = useUpdater();
  const [installing, setInstalling] = useState(false);
  const percent = updateProgressPercent();
  const current = version ? `v${version.replace(/^v/, "")}` : "";
  const canInstall = update.phase === "ready";
  const busy = update.phase === "checking" || update.phase === "downloading" || installing;

  async function install() {
    setInstalling(true);
    try {
      // installUpdate locks-or-aborts centrally before installing.
      await installUpdate();
    } finally {
      setInstalling(false);
    }
  }

  if (!isDesktop) {
    return (
      <div className="small muted" style={{ marginTop: 8 }}>
        {t("updates_unavailable")}
      </div>
    );
  }

  return (
    <div className="grid" style={{ gap: 10, marginTop: 8 }}>
      <div className="row" style={{ gap: 10, flexWrap: "wrap", alignItems: "center" }}>
        <div className="small muted">
          {current ? t("updates_current", { version: current }) : t("updates_idle")}
        </div>
        <button
          className="btn sm"
          type="button"
          disabled={busy}
          onClick={() => void checkForUpdate({ manual: true, download: true })}
        >
          <RefreshCw size={13} /> {t("updates_check")}
        </button>
        {canInstall ? (
          <button className="btn primary sm" type="button" disabled={installing} onClick={() => void install()}>
            <ShieldCheck size={13} /> {t("updates_install")}
          </button>
        ) : null}
      </div>

      <div className="small" role="status" aria-live="polite" style={{ color: update.phase === "error" ? "var(--danger)" : undefined }}>
        {updatePhaseText(t, update)}
      </div>

      {update.phase === "downloading" ? (
        <div className="update-progress" aria-hidden="true">
          <span style={{ width: percent === null ? "35%" : `${percent}%` }} />
        </div>
      ) : null}

      {update.phase === "ready" && update.notes ? (
        <details>
          <summary className="small">{t("updates_release_notes")}</summary>
          <div className="small muted" style={{ whiteSpace: "pre-wrap", marginTop: 6 }}>
            {update.notes}
          </div>
        </details>
      ) : null}

      <label className="row small" style={{ gap: 8, alignItems: "flex-start" }}>
        <input
          type="checkbox"
          checked={update.autoInstall}
          onChange={(event) => setAutoInstall(event.target.checked)}
          style={{ marginTop: 2 }}
        />
        <span>
          <span style={{ fontWeight: 560 }}>{t("updates_auto")}</span>
          <span className="muted" style={{ display: "block", marginTop: 2 }}>{t("updates_auto_hint")}</span>
        </span>
      </label>

      <div className="small faint">{t("updates_secure")}</div>
      {update.lastChecked ? (
        <div className="small faint">{t("updates_last_checked", { date: formatDateTime(update.lastChecked) })}</div>
      ) : null}
    </div>
  );
}

function AddOperatorModal({
  onClose,
  onCreated,
}: {
  onClose: () => void;
  onCreated: () => Promise<void>;
}) {
  const t = useT();
  const [displayName, setDisplayName] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [current, setCurrent] = useState("");
  const [role, setRole] = useState("hr_operator");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("create_operator", {
        display_name: displayName,
        username,
        password,
        current_password: current,
        role,
      });
      await onCreated();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const mismatch = confirm.length > 0 && confirm !== password;
  return (
    <Modal
      title={t("settings_add_operator_title")}
      subtitle={t("settings_add_operator_sub")}
      onClose={onClose}
    >
      <form className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <Field label={t("settings_role")}>
          <select value={role} onChange={(event) => setRole(event.target.value)}>
            <option value="hr_operator">{t("role_hr_operator")}</option>
            <option value="hr_admin">{t("role_hr_admin")}</option>
            <option value="payroll_preparer">{t("role_payroll_preparer")}</option>
            <option value="payroll_approver">{t("role_payroll_approver")}</option>
            <option value="read_only_auditor">{t("role_read_only_auditor")}</option>
          </select>
        </Field>
        <Field label={t("settings_display_name")}><input value={displayName} onChange={(event) => setDisplayName(event.target.value)} required autoFocus /></Field>
        <Field label={t("common_username")}><input value={username} onChange={(event) => setUsername(event.target.value)} autoComplete="off" required /></Field>
        <Field label={t("settings_their_password")} hint={t("settings_password_hint")}><PasswordField value={password} onChange={setPassword} autoComplete="new-password" required /></Field>
        <Field label={t("settings_confirm_their_password")}><PasswordField value={confirm} onChange={setConfirm} autoComplete="new-password" required /></Field>
        <Field label={t("settings_your_password")} hint={t("settings_your_password_hint")}><PasswordField value={current} onChange={setCurrent} autoComplete="current-password" required /></Field>
        {mismatch ? <div className="small" style={{ color: "var(--danger)" }}>{t("login_passwords_mismatch")}</div> : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        <button className="btn primary" type="submit" disabled={busy || !displayName || !username || password.length < 12 || confirm !== password || !current}>
          {busy ? t("settings_adding") : t("settings_add_operator")}
        </button>
      </form>
    </Modal>
  );
}

function ChangePasswordModal({ onClose }: { onClose: () => void }) {
  const t = useT();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      await command("change_password", {
        current_password: current,
        new_password: next,
      });
      setNotice(t("settings_password_changed"));
      setCurrent("");
      setNext("");
      setConfirm("");
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const mismatch = confirm.length > 0 && confirm !== next;
  return (
    <Modal title={t("settings_change_password_title")} subtitle={t("settings_change_password_sub")} onClose={onClose}>
      <form className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <Field label={t("settings_current_password")}>
          <PasswordField value={current} onChange={setCurrent} autoComplete="current-password" required />
        </Field>
        <Field label={t("common_new_password")} hint={t("settings_password_hint")}>
          <PasswordField value={next} onChange={setNext} autoComplete="new-password" required />
        </Field>
        <Field label={t("common_confirm_password")}>
          <PasswordField value={confirm} onChange={setConfirm} autoComplete="new-password" required />
        </Field>
        {mismatch ? <div className="small" style={{ color: "var(--danger)" }}>{t("login_passwords_mismatch")}</div> : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {notice ? <div className="small muted">{notice}</div> : null}
        <button className="btn primary" type="submit" disabled={busy || next.length < 12 || confirm !== next || !current}>
          {busy ? t("settings_changing") : t("settings_change_password_title")}
        </button>
      </form>
    </Modal>
  );
}

function SecurityRow({ label, enabled, note }: { label: string; enabled: boolean; note?: string }) {
  const t = useT();
  return (
    <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
      <span className="row small" style={{ gap: 7 }}>
        {enabled ? <CheckCircle2 size={13} style={{ color: "var(--success)" }} /> : <Lock size={13} className="faint" />}
        {label}
      </span>
      <span className="small faint">{note ?? (enabled ? t("settings_on") : t("settings_off"))}</span>
    </div>
  );
}

function EmployeeImportCard({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<EmployeeCsvOutcome | null>(null);
  const [error, setError] = useState<string | null>(null);
  return (
    <section className="card card-pad">
      <div style={{ fontWeight: 620 }}>{t("settings_import_csv_title")}</div>
      <div className="small muted" style={{ marginTop: 4 }}>
        {t("settings_import_csv_body")}
      </div>
      <input
        type="file"
        accept=".csv,text/csv"
        aria-label={t("settings_import_csv_aria")}
        disabled={busy || readOnly}
        style={{ marginTop: 10 }}
        onChange={async (event) => {
          const file = event.target.files?.[0];
          if (!file || readOnly) return;
          setBusy(true);
          setError(null);
          setResult(null);
          try {
            const csv = await file.text();
            const outcome = await command<EmployeeCsvOutcome>("import_employees_csv", { csv });
            setResult(outcome);
            await Promise.all([
              queryClient.invalidateQueries({ queryKey: ["employees"] }),
              queryClient.invalidateQueries({ queryKey: ["today"] }),
            ]);
          } catch (caught) {
            setError(message(caught));
          } finally {
            setBusy(false);
            event.target.value = "";
          }
        }}
      />
      {result ? (
        <div className="small" style={{ marginTop: 8 }}>
          {t("settings_imported_employees", { count: result.imported })}
          {result.errors.length > 0 ? ` ${t("settings_rejected", { errors: result.errors.join("; ") })}` : ""}
        </div>
      ) : null}
      {error ? <ErrorBox>{error}</ErrorBox> : null}
    </section>
  );
}

function EmailCard({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [fromName, setFromName] = useState("");
  const [fromEmail, setFromEmail] = useState("");
  const [replyTo, setReplyTo] = useState("");
  const [enabled, setEnabled] = useState(false);
  const [automationEnabled, setAutomationEnabled] = useState(false);
  const [apiKey, setApiKey] = useState("");
  const [clearKey, setClearKey] = useState(false);
  const [emailPassword, setEmailPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [testTo, setTestTo] = useState("");
  const [testBusy, setTestBusy] = useState(false);
  const [testResult, setTestResult] = useState<EmailOutboxEntry | null>(null);
  const [testError, setTestError] = useState<string | null>(null);
  const [outboxBusyId, setOutboxBusyId] = useState<string | null>(null);
  const [outboxError, setOutboxError] = useState<string | null>(null);
  const [dispatchBusy, setDispatchBusy] = useState(false);
  const [reauthOpen, setReauthOpen] = useState(false);
  const adopted = useRef(false);

  const emailConfig = useQuery({
    queryKey: ["email-config"],
    queryFn: () => command<EmailConfigView>("email_config"),
  });
  const outbox = useQuery({
    queryKey: ["email-outbox"],
    queryFn: () => command<EmailOutboxEntry[]>("list_email_outbox", { limit: 25 }),
  });
  const configured = emailConfig.data?.configured ?? false;

  useEffect(() => {
    if (adopted.current || !emailConfig.data) return;
    const config = emailConfig.data.config;
    setFromName(config.from_name);
    setFromEmail(config.from_email);
    setReplyTo(config.reply_to ?? "");
    setEnabled(config.enabled);
    setAutomationEnabled(config.automation_enabled);
    adopted.current = true;
  }, [emailConfig.data]);

  async function performSave() {
    if (emailPassword.trim()) {
      await command("reauth", { password: emailPassword });
    }
    const saved = await command<EmailConfigView>("save_email_config", {
      input: {
        from_name: fromName.trim(),
        from_email: fromEmail.trim(),
        reply_to: replyTo.trim() || null,
        enabled,
        automation_enabled: automationEnabled,
        api_key: apiKey.trim() || null,
        clear_key: clearKey,
      },
    });
    queryClient.setQueryData(["email-config"], saved);
    setApiKey("");
    setClearKey(false);
    setEmailPassword("");
    toast.ok(t("email_saved_toast"));
    await queryClient.invalidateQueries({ queryKey: ["email-config"] });
  }

  async function save(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await performSave();
    } catch (caught) {
      // Same reauth recovery as the messaging/psych cards: an expired
      // reauth window re-prompts instead of dead-ending the save.
      if (isReauthError(caught)) setReauthOpen(true);
      else setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function sendTest(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setTestBusy(true);
    setTestError(null);
    setTestResult(null);
    try {
      const entry = await command<EmailOutboxEntry>("send_test_email", {
        to: testTo.trim(),
      });
      setTestResult(entry);
      toast.ok(t("email_test_sent", { to: entry.to_address }));
    } catch (caught) {
      setTestError(errorMessage(caught));
    } finally {
      setTestBusy(false);
      await queryClient.invalidateQueries({ queryKey: ["email-outbox"] });
    }
  }

  async function retryOutbox(entry: EmailOutboxEntry) {
    if (readOnly) return;
    setOutboxBusyId(entry.id);
    setOutboxError(null);
    try {
      await command("retry_email_outbox", { id: entry.id });
      toast.ok(t("email_outbox_retry_done"));
      await queryClient.invalidateQueries({ queryKey: ["email-outbox"] });
    } catch (caught) {
      setOutboxError(errorMessage(caught));
    } finally {
      setOutboxBusyId(null);
      await queryClient.invalidateQueries({ queryKey: ["email-outbox"] });
    }
  }

  async function dispatchOutbox() {
    if (readOnly) return;
    setDispatchBusy(true);
    setOutboxError(null);
    try {
      const delivered = await command<number>("dispatch_email_outbox");
      toast.ok(t("email_dispatch_done", { count: delivered }));
      await queryClient.invalidateQueries({ queryKey: ["email-outbox"] });
    } catch (caught) {
      setOutboxError(errorMessage(caught));
    } finally {
      setDispatchBusy(false);
    }
  }

  function outboxStatusLabel(status: EmailOutboxEntry["status"]): string {
    if (status === "sent") return t("email_status_sent");
    if (status === "failed") return t("email_status_failed");
    return t("email_status_queued");
  }

  // Same guard as the messaging card: render the editable form only after
  // the saved config has loaded, so the one-time adoption effect can never
  // overwrite values typed before it ran.
  if (emailConfig.isLoading) {
    return (
      <section className="card" aria-busy="true">
        <div className="card-head">
          <Mail size={15} />
          <h2>{t("email_title")}</h2>
          <span className="sub">{t("email_sub")}</span>
        </div>
        <div className="card-pad small muted">{t("common_loading")}</div>
      </section>
    );
  }

  return (
    <div className="grid" style={{ gap: 16 }}>
      <section className="card">
        <div className="card-head">
          <Mail size={15} />
          <h2>{t("email_title")}</h2>
          <span className="sub">{t("email_sub")}</span>
        </div>
        <div className="card-pad grid" style={{ gap: 12 }}>
          <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
            <StatusPill
              tone={configured ? "ok" : "neutral"}
              label={configured ? t("settings_configured") : t("email_not_configured")}
            />
          </div>
          {emailConfig.isError ? (
            <ErrorBox>
              {errorMessage(emailConfig.error)}{" "}
              <button className="btn sm" type="button" onClick={() => void emailConfig.refetch()}>
                {t("retry")}
              </button>
            </ErrorBox>
          ) : null}
          <form onSubmit={save} className="grid" style={{ gap: 10 }}>
            <div className="form-grid">
              <Field label={t("email_from_name")}>
                <input value={fromName} onChange={(event) => setFromName(event.target.value)} />
              </Field>
              <Field label={t("email_from_email")}>
                <input
                  type="email"
                  value={fromEmail}
                  onChange={(event) => setFromEmail(event.target.value)}
                />
              </Field>
              <Field label={t("email_reply_to")}>
                <input
                  type="email"
                  value={replyTo}
                  onChange={(event) => setReplyTo(event.target.value)}
                />
              </Field>
              <Field label={t("settings_api_key")}>
                <PasswordField
                  value={apiKey}
                  onChange={(value) => {
                    setApiKey(value);
                    if (clearKey) setClearKey(false);
                  }}
                  placeholder={
                    configured ? t("email_api_key_saved_placeholder") : "re_..."
                  }
                />
              </Field>
            </div>
            <label className="row small" style={{ gap: 8 }}>
              <input
                type="checkbox"
                checked={enabled}
                onChange={(event) => setEnabled(event.target.checked)}
              />
              {t("email_enabled")}
            </label>
            <label className="row small" style={{ gap: 8, alignItems: "flex-start" }}>
              <input
                type="checkbox"
                checked={automationEnabled}
                onChange={(event) => setAutomationEnabled(event.target.checked)}
                style={{ marginTop: 3 }}
              />
              <span>{t("email_automation_enabled")}</span>
            </label>
            {configured ? (
              <label className="row small" style={{ gap: 8 }}>
                <input
                  type="checkbox"
                  checked={clearKey}
                  onChange={(event) => {
                    setClearKey(event.target.checked);
                    if (event.target.checked) setApiKey("");
                  }}
                />
                {t("email_clear_key")}
              </label>
            ) : null}
            <Field label={t("settings_provider_reauth")} hint={t("email_reauth_hint")}>
              <PasswordField
                value={emailPassword}
                onChange={setEmailPassword}
                autoComplete="current-password"
                placeholder=""
              />
            </Field>
            {error ? <ErrorBox>{error}</ErrorBox> : null}
            <div>
              <button className="btn primary" type="submit" disabled={busy || readOnly}>
                {busy ? t("common_saving") : t("email_save")}
              </button>
            </div>
          </form>
        </div>
      </section>

      <section className="card">
        <div className="card-head">
          <Mail size={15} />
          <h2>{t("email_test_title")}</h2>
        </div>
        <div className="card-pad grid" style={{ gap: 10 }}>
          <form
            onSubmit={sendTest}
            className="row"
            style={{ gap: 8, flexWrap: "wrap", alignItems: "flex-end" }}
          >
            <div style={{ flex: 1, minWidth: 220 }}>
              <Field label={t("email_test_to")}>
                <input
                  type="email"
                  value={testTo}
                  onChange={(event) => setTestTo(event.target.value)}
                  required
                />
              </Field>
            </div>
            <button
              className="btn primary"
              type="submit"
              disabled={readOnly || testBusy || !testTo.trim()}
            >
              {testBusy ? t("email_test_sending") : t("email_test_send")}
            </button>
          </form>
          {testError ? <ErrorBox>{testError}</ErrorBox> : null}
          {testResult ? (
            <div className="small muted" role="status">
              {t("email_test_sent", { to: testResult.to_address })}
            </div>
          ) : null}
        </div>
      </section>

      <section className="card">
        <div className="card-head">
          <Mail size={15} />
          <h2>{t("email_outbox_title")}</h2>
          <button
            className="btn sm"
            type="button"
            style={{ marginLeft: "auto" }}
            disabled={
              readOnly ||
              dispatchBusy ||
              !configured ||
              !(emailConfig.data?.config.enabled ?? false)
            }
            title={
              readOnly
                ? t("role_readonly_note")
                : !configured
                  ? t("email_not_configured")
                  : undefined
            }
            onClick={() => void dispatchOutbox()}
          >
            {dispatchBusy ? t("email_dispatch_sending") : t("email_dispatch")}
          </button>
        </div>
        {outboxError ? (
          <div className="card-pad">
            <ErrorBox>{outboxError}</ErrorBox>
          </div>
        ) : null}
        <QueryState
          isLoading={outbox.isLoading}
          isError={outbox.isError}
          error={outbox.error}
          onRetry={() => void outbox.refetch()}
          empty={(outbox.data ?? []).length === 0}
          emptyTitle={t("email_outbox_empty")}
        >
          <div>
            {(outbox.data ?? []).map((entry) => (
              <div
                key={entry.id}
                className="list-row"
                style={{ alignItems: "flex-start", flexWrap: "wrap" }}
              >
                <div className="grow">
                  <div className="title wrap">{entry.subject}</div>
                  <div className="meta wrap">
                    {entry.event} · {entry.to_address} · {formatDateTime(entry.created_at)}
                  </div>
                  {entry.error ? (
                    <div className="small" style={{ color: "var(--danger)", marginTop: 4 }}>
                      {t("email_outbox_error_label", { error: entry.error })}
                    </div>
                  ) : null}
                  <div className="small faint" style={{ marginTop: 2 }}>
                    {t("email_outbox_attempts", { count: entry.attempts })}
                  </div>
                </div>
                <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                  <StatusPill
                    tone={
                      entry.status === "sent" ? "ok" : entry.status === "failed" ? "bad" : "info"
                    }
                    label={outboxStatusLabel(entry.status)}
                  />
                  {entry.status !== "sent" ? (
                    <button
                      className="btn sm"
                      type="button"
                      disabled={readOnly || outboxBusyId === entry.id}
                      onClick={() => void retryOutbox(entry)}
                    >
                      {t("email_outbox_retry")}
                    </button>
                  ) : null}
                </div>
              </div>
            ))}
          </div>
        </QueryState>
      </section>
      {reauthOpen ? (
        <ReauthModal onClose={() => setReauthOpen(false)} onConfirmed={performSave} />
      ) : null}
    </div>
  );
}

function message(caught: unknown): string {
  return errorMessage(caught);
}

function errorCode(caught: unknown): string {
  return typeof caught === "object" && caught && "code" in caught
    ? String((caught as { code: unknown }).code)
    : "";
}

function isReauthError(caught: unknown): boolean {
  const code = errorCode(caught);
  return code === "E_REAUTH_REQUIRED" || code === "E_UNAUTHENTICATED";
}

function maskRecipient(value: string): string {
  const trimmed = value.trim();
  if (trimmed.length <= 4) return trimmed;
  return `••••${trimmed.slice(-4)}`;
}

function ReauthModal({
  onClose,
  onConfirmed,
}: {
  onClose: () => void;
  onConfirmed: () => Promise<void>;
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
      await onConfirmed();
      onClose();
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("settings_reauth_modal_title")}
      subtitle={t("settings_reauth_modal_sub")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" type="button" onClick={onClose} disabled={busy}>
            {t("cancel")}
          </button>
          <button
            className="btn primary"
            type="submit"
            form="settings-reauth-form"
            disabled={busy || !password}
          >
            {busy ? t("common_saving") : t("confirm")}
          </button>
        </>
      }
    >
      <form id="settings-reauth-form" className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <Field label={t("settings_provider_reauth")} hint={t("settings_reauth_modal_hint")}>
          <PasswordField
            value={password}
            onChange={setPassword}
            autoFocus
            autoComplete="current-password"
          />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function MessagingCard({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [provider, setProvider] = useState<"twilio" | "meta">("twilio");
  const [enabled, setEnabled] = useState(false);
  const [twilioAccountSid, setTwilioAccountSid] = useState("");
  const [twilioSmsFrom, setTwilioSmsFrom] = useState("");
  const [twilioWhatsappFrom, setTwilioWhatsappFrom] = useState("");
  const [twilioCallbackUrl, setTwilioCallbackUrl] = useState("");
  const [metaPhoneNumberId, setMetaPhoneNumberId] = useState("");
  const [twilioToken, setTwilioToken] = useState("");
  const [metaToken, setMetaToken] = useState("");
  const [clearTwilio, setClearTwilio] = useState(false);
  const [clearMeta, setClearMeta] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [reauthOpen, setReauthOpen] = useState(false);
  const [outboxBusyId, setOutboxBusyId] = useState<string | null>(null);
  const [outboxError, setOutboxError] = useState<string | null>(null);
  const [dispatchBusy, setDispatchBusy] = useState(false);
  const adopted = useRef(false);

  const messagingConfig = useQuery({
    queryKey: ["messaging-config"],
    queryFn: () => command<MessagingConfigView>("messaging_config"),
  });
  const outbox = useQuery({
    queryKey: ["messaging-outbox"],
    queryFn: () => command<MessagingOutboxEntry[]>("list_messaging_outbox", { limit: 20 }),
  });
  const twilioConfigured = messagingConfig.data?.twilio_configured ?? false;
  const metaConfigured = messagingConfig.data?.meta_configured ?? false;

  useEffect(() => {
    if (adopted.current || !messagingConfig.data) return;
    const config = messagingConfig.data.config;
    setProvider(config.provider === "meta" ? "meta" : "twilio");
    setEnabled(config.enabled);
    setTwilioAccountSid(config.twilio_account_sid);
    setTwilioSmsFrom(config.twilio_sms_from);
    setTwilioWhatsappFrom(config.twilio_whatsapp_from);
    setTwilioCallbackUrl(config.twilio_status_callback_url ?? "");
    setMetaPhoneNumberId(config.meta_phone_number_id);
    adopted.current = true;
  }, [messagingConfig.data]);

  function buildInput(): MessagingConfigInput {
    return {
      provider,
      enabled,
      twilio_account_sid: twilioAccountSid.trim(),
      twilio_sms_from: twilioSmsFrom.trim(),
      twilio_whatsapp_from: twilioWhatsappFrom.trim(),
      twilio_status_callback_url: twilioCallbackUrl.trim() || null,
      meta_phone_number_id: metaPhoneNumberId.trim(),
      twilio_auth_token: twilioToken.trim() || null,
      meta_access_token: metaToken.trim() || null,
      clear_twilio_token: clearTwilio,
      clear_meta_token: clearMeta,
    };
  }

  async function performSave() {
    const saved = await command<MessagingConfigView>("save_messaging_config", {
      input: buildInput(),
    });
    queryClient.setQueryData(["messaging-config"], saved);
    setTwilioToken("");
    setMetaToken("");
    setClearTwilio(false);
    setClearMeta(false);
    toast.ok(t("msg_saved_toast"));
    await queryClient.invalidateQueries({ queryKey: ["messaging-config"] });
  }

  async function save(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await performSave();
    } catch (caught) {
      if (isReauthError(caught)) setReauthOpen(true);
      else setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function retryOutbox(entry: MessagingOutboxEntry) {
    if (readOnly) return;
    setOutboxBusyId(entry.id);
    setOutboxError(null);
    try {
      await command<MessagingOutboxEntry>("retry_messaging_outbox", { id: entry.id });
      toast.ok(t("msg_outbox_retry_done"));
      await queryClient.invalidateQueries({ queryKey: ["messaging-outbox"] });
    } catch (caught) {
      setOutboxError(message(caught));
    } finally {
      setOutboxBusyId(null);
    }
  }

  async function dispatchOutbox() {
    if (readOnly) return;
    setDispatchBusy(true);
    setOutboxError(null);
    try {
      const delivered = await command<number>("dispatch_messaging_outbox");
      toast.ok(t("msg_dispatch_done", { count: delivered }));
      await queryClient.invalidateQueries({ queryKey: ["messaging-outbox"] });
    } catch (caught) {
      setOutboxError(message(caught));
    } finally {
      setDispatchBusy(false);
    }
  }

  function statusLabel(status: MessagingDeliveryStatus): string {
    if (status === "queued") return t("msg_status_queued");
    if (status === "sending") return t("msg_status_sending");
    if (status === "sent") return t("msg_status_sent");
    if (status === "delivered") return t("msg_status_delivered");
    if (status === "read") return t("msg_status_read");
    if (status === "undelivered") return t("msg_status_undelivered");
    if (status === "failed") return t("msg_status_failed");
    return t("msg_status_canceled");
  }

  function statusTone(status: MessagingDeliveryStatus): "ok" | "bad" | "info" | "warn" | "neutral" {
    if (status === "sent" || status === "delivered" || status === "read") return "ok";
    if (status === "failed" || status === "undelivered") return "bad";
    if (status === "sending") return "info";
    if (status === "queued") return "warn";
    return "neutral";
  }

  const canRetry = (status: MessagingDeliveryStatus) =>
    status !== "sent" && status !== "delivered" && status !== "read";

  // Render the editable form only after the saved config has loaded, so the
  // one-time adoption effect can never overwrite values typed before it ran.
  if (messagingConfig.isLoading) {
    return (
      <section className="card" aria-busy="true">
        <div className="card-head">
          <MessageCircle size={15} />
          <h2>{t("msg_title")}</h2>
          <span className="sub">{t("msg_sub")}</span>
        </div>
        <div className="card-pad small muted">{t("common_loading")}</div>
      </section>
    );
  }

  return (
    <div className="grid" style={{ gap: 16 }}>
      <section className="card">
        <div className="card-head">
          <MessageCircle size={15} />
          <h2>{t("msg_title")}</h2>
          <span className="sub">{t("msg_sub")}</span>
        </div>
        <div className="card-pad grid" style={{ gap: 12 }}>
          <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
            <StatusPill
              tone={twilioConfigured ? "ok" : "neutral"}
              label={
                twilioConfigured ? t("msg_twilio_token_configured") : t("msg_twilio_token_missing")
              }
            />
            <StatusPill
              tone={metaConfigured ? "ok" : "neutral"}
              label={metaConfigured ? t("msg_meta_token_configured") : t("msg_meta_token_missing")}
            />
          </div>
          {messagingConfig.isError ? (
            <ErrorBox>
              {errorMessage(messagingConfig.error)}{" "}
              <button className="btn sm" type="button" onClick={() => void messagingConfig.refetch()}>
                {t("retry")}
              </button>
            </ErrorBox>
          ) : null}
          <form onSubmit={save} className="grid" style={{ gap: 10 }}>
            <div className="form-grid">
              <Field label={t("msg_provider_label")}>
                <select
                  value={provider}
                  onChange={(event) =>
                    setProvider(event.target.value === "meta" ? "meta" : "twilio")
                  }
                >
                  <option value="twilio">{t("msg_provider_twilio")}</option>
                  <option value="meta">{t("msg_provider_meta")}</option>
                </select>
              </Field>
            </div>
            <label className="row small" style={{ gap: 8 }}>
              <input
                type="checkbox"
                checked={enabled}
                onChange={(event) => setEnabled(event.target.checked)}
              />
              {t("msg_enabled")}
            </label>
            {provider === "twilio" ? (
              <div className="form-grid">
                <Field label={t("msg_twilio_account_sid")}>
                  <input
                    value={twilioAccountSid}
                    onChange={(event) => setTwilioAccountSid(event.target.value)}
                  />
                </Field>
                <Field label={t("msg_twilio_sms_from")}>
                  <input
                    value={twilioSmsFrom}
                    onChange={(event) => setTwilioSmsFrom(event.target.value)}
                  />
                </Field>
                <Field label={t("msg_twilio_whatsapp_from")}>
                  <input
                    value={twilioWhatsappFrom}
                    onChange={(event) => setTwilioWhatsappFrom(event.target.value)}
                  />
                </Field>
                <Field label={t("msg_twilio_status_callback_url")}>
                  <input
                    value={twilioCallbackUrl}
                    onChange={(event) => setTwilioCallbackUrl(event.target.value)}
                  />
                </Field>
                <Field label={t("msg_twilio_auth_token")}>
                  <PasswordField
                    value={twilioToken}
                    onChange={(value) => {
                      setTwilioToken(value);
                      if (clearTwilio) setClearTwilio(false);
                    }}
                    placeholder={
                      twilioConfigured ? t("msg_token_saved_placeholder") : ""
                    }
                  />
                </Field>
              </div>
            ) : (
              <div className="form-grid">
                <Field label={t("msg_meta_phone_number_id")}>
                  <input
                    value={metaPhoneNumberId}
                    onChange={(event) => setMetaPhoneNumberId(event.target.value)}
                  />
                </Field>
                <Field label={t("msg_meta_access_token")}>
                  <PasswordField
                    value={metaToken}
                    onChange={(value) => {
                      setMetaToken(value);
                      if (clearMeta) setClearMeta(false);
                    }}
                    placeholder={metaConfigured ? t("msg_token_saved_placeholder") : ""}
                  />
                </Field>
              </div>
            )}
            {provider === "twilio" && twilioConfigured ? (
              <label className="row small" style={{ gap: 8 }}>
                <input
                  type="checkbox"
                  checked={clearTwilio}
                  onChange={(event) => {
                    setClearTwilio(event.target.checked);
                    if (event.target.checked) setTwilioToken("");
                  }}
                />
                {t("msg_clear_twilio_token")}
              </label>
            ) : null}
            {provider === "meta" && metaConfigured ? (
              <label className="row small" style={{ gap: 8 }}>
                <input
                  type="checkbox"
                  checked={clearMeta}
                  onChange={(event) => {
                    setClearMeta(event.target.checked);
                    if (event.target.checked) setMetaToken("");
                  }}
                />
                {t("msg_clear_meta_token")}
              </label>
            ) : null}
            {error ? <ErrorBox>{error}</ErrorBox> : null}
            <div>
              <button className="btn primary" type="submit" disabled={busy || readOnly}>
                {busy ? t("common_saving") : t("msg_save")}
              </button>
            </div>
          </form>
        </div>
      </section>

      <section className="card">
        <div className="card-head">
          <MessageCircle size={15} />
          <h2>{t("msg_outbox_title")}</h2>
          <div className="row" style={{ marginLeft: "auto", gap: 6 }}>
            <button
              className="btn ghost sm"
              type="button"
              onClick={() => void outbox.refetch()}
              aria-label={t("msg_refresh")}
              title={t("msg_refresh")}
            >
              <RefreshCw size={13} />
            </button>
            <button
              className="btn sm"
              type="button"
              disabled={
                readOnly ||
                dispatchBusy ||
                !(messagingConfig.data?.config.enabled ?? false)
              }
              title={
                readOnly
                  ? t("role_readonly_note")
                  : !(messagingConfig.data?.config.enabled ?? false)
                    ? t("error_E_MESSAGING_DISABLED")
                    : undefined
              }
              onClick={() => void dispatchOutbox()}
            >
              {dispatchBusy ? t("msg_dispatch_sending") : t("msg_dispatch")}
            </button>
          </div>
        </div>
        {outboxError ? (
          <div className="card-pad">
            <ErrorBox>{outboxError}</ErrorBox>
          </div>
        ) : null}
        <QueryState
          isLoading={outbox.isLoading}
          isError={outbox.isError}
          error={outbox.error}
          onRetry={() => void outbox.refetch()}
          empty={(outbox.data ?? []).length === 0}
          emptyTitle={t("msg_outbox_empty")}
        >
          <div>
            {(outbox.data ?? []).map((entry) => (
              <div
                key={entry.id}
                className="list-row"
                style={{ alignItems: "flex-start", flexWrap: "wrap" }}
              >
                <div className="grow">
                  <div className="title wrap">
                    {entry.channel} · {entry.provider} ·{" "}
                    {t("msg_outbox_recipient", { recipient: maskRecipient(entry.recipient_msisdn) })}
                  </div>
                  <div className="meta wrap">
                    {entry.purpose} · {formatDateTime(entry.created_at)}
                  </div>
                  <div className="small" style={{ marginTop: 4 }}>
                    {entry.body.length > 140 ? `${entry.body.slice(0, 140)}…` : entry.body}
                  </div>
                  {entry.error ? (
                    <div className="small" style={{ color: "var(--danger)", marginTop: 4 }}>
                      {entry.error_code
                        ? `${t("msg_outbox_error_code_label", { code: entry.error_code })} · `
                        : ""}
                      {t("msg_outbox_error_label", { error: entry.error })}
                    </div>
                  ) : null}
                  <div className="small faint" style={{ marginTop: 2 }}>
                    {t("msg_outbox_attempts", { count: entry.attempts })}
                  </div>
                </div>
                <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                  <StatusPill tone={statusTone(entry.status)} label={statusLabel(entry.status)} />
                  {canRetry(entry.status) ? (
                    <button
                      className="btn sm"
                      type="button"
                      disabled={readOnly || outboxBusyId === entry.id}
                      onClick={() => void retryOutbox(entry)}
                    >
                      {t("msg_outbox_retry")}
                    </button>
                  ) : null}
                </div>
              </div>
            ))}
          </div>
        </QueryState>
      </section>
      {reauthOpen ? (
        <ReauthModal onClose={() => setReauthOpen(false)} onConfirmed={performSave} />
      ) : null}
    </div>
  );
}

interface ScaleRow {
  key: string;
  value: string;
}

function PsychProviderCard({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [providerId, setProviderId] = useState("");
  const [minAptitudeBp, setMinAptitudeBp] = useState("");
  const [scales, setScales] = useState<ScaleRow[]>([]);
  const [secret, setSecret] = useState("");
  const [clearSecret, setClearSecret] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [reauthOpen, setReauthOpen] = useState(false);
  const adopted = useRef(false);

  const psychConfig = useQuery({
    queryKey: ["psych-provider-config"],
    queryFn: () => command<PsychProviderConfigView>("psych_provider_config"),
  });
  const secretConfigured = psychConfig.data?.secret_configured ?? false;

  useEffect(() => {
    if (adopted.current || !psychConfig.data) return;
    const config = psychConfig.data.config;
    setProviderId(config.provider_id);
    setMinAptitudeBp(config.min_aptitude_bp == null ? "" : String(config.min_aptitude_bp));
    setScales(
      Object.entries(config.required_scale_minimums).map(([key, value]) => ({
        key,
        value: String(value),
      })),
    );
    adopted.current = true;
  }, [psychConfig.data]);

  function buildInput(): PsychProviderConfigInput | null {
    const minimums: Record<string, number> = {};
    for (const row of scales) {
      const key = row.key.trim();
      if (!key) continue;
      const value = Number(row.value);
      if (row.value.trim() === "" || !Number.isFinite(value)) {
        setError(t("psych_scale_invalid"));
        return null;
      }
      minimums[key] = value;
    }
    let aptitude: number | null = null;
    if (minAptitudeBp.trim() !== "") {
      const parsed = Number(minAptitudeBp);
      if (!Number.isFinite(parsed)) {
        setError(t("psych_aptitude_invalid"));
        return null;
      }
      aptitude = Math.round(parsed);
    }
    return {
      provider_id: providerId.trim(),
      min_aptitude_bp: aptitude,
      required_scale_minimums: minimums,
      provider_secret: secret.trim() || null,
      clear_secret: clearSecret,
    };
  }

  async function performSave(input: PsychProviderConfigInput) {
    const saved = await command<PsychProviderConfigView>("save_psych_provider_config", {
      input,
    });
    queryClient.setQueryData(["psych-provider-config"], saved);
    setSecret("");
    setClearSecret(false);
    toast.ok(t("psych_saved_toast"));
    await queryClient.invalidateQueries({ queryKey: ["psych-provider-config"] });
  }

  async function save(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const input = buildInput();
      if (!input) return;
      await performSave(input);
    } catch (caught) {
      if (isReauthError(caught)) setReauthOpen(true);
      else setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function confirmReauth() {
    const input = buildInput();
    if (!input) return;
    await performSave(input);
  }

  function updateScale(index: number, patch: Partial<ScaleRow>) {
    setScales((rows) => rows.map((row, at) => (at === index ? { ...row, ...patch } : row)));
  }

  // Same guard as the messaging card: wait for the saved config before
  // showing the editable form so the adoption effect cannot clobber edits.
  if (psychConfig.isLoading) {
    return (
      <section className="card" aria-busy="true">
        <div className="card-head">
          <Brain size={15} />
          <h2>{t("psych_title")}</h2>
          <span className="sub">{t("psych_sub")}</span>
        </div>
        <div className="card-pad small muted">{t("common_loading")}</div>
      </section>
    );
  }

  return (
    <section className="card">
      <div className="card-head">
        <Brain size={15} />
        <h2>{t("psych_title")}</h2>
        <span className="sub">{t("psych_sub")}</span>
      </div>
      <div className="card-pad grid" style={{ gap: 12 }}>
        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
          <StatusPill
            tone={secretConfigured ? "ok" : "neutral"}
            label={secretConfigured ? t("psych_secret_configured") : t("psych_secret_missing")}
          />
        </div>
        {psychConfig.isError ? (
          <ErrorBox>
            {errorMessage(psychConfig.error)}{" "}
            <button className="btn sm" type="button" onClick={() => void psychConfig.refetch()}>
              {t("retry")}
            </button>
          </ErrorBox>
        ) : null}
        <form onSubmit={save} className="grid" style={{ gap: 10 }}>
          <div className="form-grid">
            <Field label={t("psych_provider_id")}>
              <input
                value={providerId}
                onChange={(event) => setProviderId(event.target.value)}
              />
            </Field>
            <Field label={t("psych_min_aptitude_bp")} hint={t("psych_min_aptitude_bp_hint")}>
              <input
                type="number"
                min="0"
                max="10000"
                step="1"
                value={minAptitudeBp}
                onChange={(event) => setMinAptitudeBp(event.target.value)}
              />
            </Field>
          </div>
          <div className="grid" style={{ gap: 8 }}>
            <div className="row" style={{ justifyContent: "space-between" }}>
              <div className="small" style={{ fontWeight: 600 }}>
                {t("psych_scales_label")}
              </div>
              <button
                className="btn sm"
                type="button"
                disabled={readOnly}
                onClick={() => setScales((rows) => [...rows, { key: "", value: "" }])}
              >
                <Plus size={13} /> {t("psych_add_scale")}
              </button>
            </div>
            {scales.length === 0 ? (
              <div className="small muted">{t("psych_scales_empty")}</div>
            ) : (
              scales.map((row, index) => (
                <div className="row" key={index} style={{ gap: 8 }}>
                  <input
                    value={row.key}
                    onChange={(event) => updateScale(index, { key: event.target.value })}
                    placeholder={t("psych_scale_key_placeholder")}
                    aria-label={t("psych_scale_key")}
                    style={{ flex: 1 }}
                  />
                  <input
                    type="number"
                    step="any"
                    value={row.value}
                    onChange={(event) => updateScale(index, { value: event.target.value })}
                    placeholder={t("psych_scale_value_placeholder")}
                    aria-label={t("psych_scale_value")}
                    style={{ width: 130 }}
                  />
                  <button
                    className="btn ghost sm"
                    type="button"
                    disabled={readOnly}
                    aria-label={t("psych_remove_scale")}
                    title={t("psych_remove_scale")}
                    onClick={() =>
                      setScales((rows) => rows.filter((_, at) => at !== index))
                    }
                  >
                    ×
                  </button>
                </div>
              ))
            )}
          </div>
          <div className="form-grid">
            <Field label={t("psych_provider_secret")}>
              <PasswordField
                value={secret}
                onChange={(value) => {
                  setSecret(value);
                  if (clearSecret) setClearSecret(false);
                }}
                placeholder={
                  secretConfigured ? t("psych_secret_saved_placeholder") : ""
                }
              />
            </Field>
          </div>
          {secretConfigured ? (
            <label className="row small" style={{ gap: 8 }}>
              <input
                type="checkbox"
                checked={clearSecret}
                onChange={(event) => {
                  setClearSecret(event.target.checked);
                  if (event.target.checked) setSecret("");
                }}
              />
              {t("psych_clear_secret")}
            </label>
          ) : null}
          {error ? <ErrorBox>{error}</ErrorBox> : null}
          <div>
            <button className="btn primary" type="submit" disabled={busy || readOnly}>
              {busy ? t("common_saving") : t("psych_save")}
            </button>
          </div>
        </form>
      </div>
      {reauthOpen ? (
        <ReauthModal
          onClose={() => setReauthOpen(false)}
          onConfirmed={confirmReauth}
        />
      ) : null}
    </section>
  );
}


function RecoveryKeyModal({ onClose }: { onClose: () => void }) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [key, setKey] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [rotateConfirmed, setRotateConfirmed] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function exportKey(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const value = await command<string>("recovery_key", { password });
      setKey(value);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function rotateDataKey() {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const rotated = await command<string>("rotate_database_key", { password });
      setKey(rotated);
      setRotateConfirmed(false);
      setNotice(
        t("settings_rotate_notice"),
      );
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function copyKey() {
    if (!key) return;
    try {
      await navigator.clipboard.writeText(key);
      setNotice(t("settings_copied_notice"));
      window.setTimeout(() => {
        void navigator.clipboard.writeText("").catch(() => undefined);
      }, 60_000);
    } catch {
      setNotice(t("settings_copy_failed"));
    }
  }

  return (
    <Modal
      title={t("settings_recovery_key")}
      subtitle={t("settings_recovery_modal_sub")}
      onClose={onClose}
    >
      <form className="grid" style={{ gap: 12 }} onSubmit={exportKey}>
        <Field label={t("settings_your_password")} hint={t("settings_password_before_key")}>
          <PasswordField
            value={password}
            onChange={setPassword}
            autoComplete="current-password"
            required
          />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {notice ? <div className="small muted">{notice}</div> : null}
        {key ? (
          <div className="grid" style={{ gap: 6 }}>
            <div className="small" style={{ fontWeight: 600 }}>{t("settings_recovery_key")}</div>
            <div className="row" style={{ gap: 6 }}>
              <input readOnly value={key} className="mono" aria-label={t("settings_recovery_key")} />
              <button className="btn sm" type="button" onClick={copyKey}>
                {t("settings_copy")}
              </button>
            </div>
            <div className="small faint">
              {t("settings_recovery_keep")}
            </div>
          </div>
        ) : null}
        <div className="row" style={{ gap: 8 }}>
          <button className="btn primary" type="submit" disabled={busy || !password}>
            {busy ? t("settings_checking_button") : t("settings_show_recovery")}
          </button>
        </div>
        <div className="notice" style={{ marginTop: 4 }}>
          <ShieldCheck size={15} />
          <div className="grid" style={{ gap: 8 }}>
            <div>
              <div style={{ fontWeight: 600 }}>{t("settings_rotate_title")}</div>
              <div className="small muted" style={{ marginTop: 2 }}>
                {t("settings_rotate_body")}
              </div>
            </div>
            <label className="row small" style={{ gap: 7 }}>
              <input
                type="checkbox"
                checked={rotateConfirmed}
                onChange={(event) => setRotateConfirmed(event.target.checked)}
              />
              {t("settings_rotate_confirm")}
            </label>
            <button
              className="btn sm"
              type="button"
              disabled={busy || !password || !rotateConfirmed}
              onClick={rotateDataKey}
              style={{ width: "fit-content" }}
            >
              {t("settings_rotate_button")}
            </button>
          </div>
        </div>
      </form>
    </Modal>
  );
}
