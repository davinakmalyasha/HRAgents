import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Building2,
  CheckCircle2,
  Database,
  HardDriveDownload,
  KeyRound,
  Lock,
  Plus,
  ShieldCheck,
  Users,
} from "lucide-react";
import { command, formatDateTime, isDesktop } from "../api";
import type {
  AuditVerification,
  ImportOutcome,
  OperatorView,
  ProviderCheckView,
  ProviderConfigView,
  RateTable,
  SessionView,
} from "../types";
import { ErrorBox, Field, Modal, StatusPill } from "../components/ui";
import { useLanguage, useTheme } from "../i18n";
import { ComplianceSection } from "./Compliance";

interface PublicHoliday {
  date: string;
  name: string;
}

export function Settings({ session }: { session: SessionView }) {
  const queryClient = useQueryClient();
  const { theme, resolved, setTheme } = useTheme();
  const [language, setLanguage] = useLanguage();
  const [verifyResult, setVerifyResult] = useState<AuditVerification | null>(null);
  const [verifyError, setVerifyError] = useState<string | null>(null);
  const [recoveryOpen, setRecoveryOpen] = useState(false);
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [operatorOpen, setOperatorOpen] = useState(false);
  const [complianceError, setComplianceError] = useState<string | null>(null);
  const [backupPath, setBackupPath] = useState("hragents-backup.hrbackup");
  const [exportPath, setExportPath] = useState("audit-export.json");
  const [exportResult, setExportResult] = useState<string | null>(null);
  const [backupResult, setBackupResult] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [idleMinutes, setIdleMinutes] = useState(15);
  const [idleError, setIdleError] = useState<string | null>(null);
  const [idleBusy, setIdleBusy] = useState(false);

  const info = useQuery({ queryKey: ["app-info"], queryFn: () => command<{ company: string | null }>("app_info") });
  const operators = useQuery({ queryKey: ["operators"], queryFn: () => command<OperatorView[]>("list_operators") });
  const tables = useQuery({ queryKey: ["rate-tables"], queryFn: () => command<RateTable[]>("rate_tables") });
  const idle = useQuery({
    queryKey: ["idle-lock"],
    queryFn: () => command<number | null>("setting_get", { key: "security.idle_lock_minutes" }),
  });
  const required = new Set(["bpjs_kesehatan", "bpjs_ketenagakerjaan_jht", "bpjs_ketenagakerjaan_jp", "bpjs_jkk", "bpjs_jkm", "pph21_ter", "pph21_ptkp"]);
  const verifiedRequired = (tables.data ?? []).filter((table) => table.verified && required.has(table.kind)).length;

  useEffect(() => {
    if (typeof idle.data === "number") setIdleMinutes(idle.data);
  }, [idle.data]);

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
    event.preventDefault();
    setIdleBusy(true);
    setIdleError(null);
    try {
      await command("set_idle_lock_minutes", { minutes: idleMinutes });
      await queryClient.invalidateQueries({ queryKey: ["idle-lock"] });
    } catch (caught) {
      setIdleError(message(caught));
    } finally {
      setIdleBusy(false);
    }
  }

  async function backup() {
    setBusy(true);
    setBackupResult(null);
    try {
      const size = await command<number>("backup_set", { path: backupPath });
      setBackupResult(`Encrypted backup set written: ${(size / 1024).toFixed(0)} KB (database + documents + key vault). Store it offline.`);
    } catch (caught) {
      setBackupResult(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Settings</h1>
          <p>Company, operators, statutory tables, backup, and the audit chain.</p>
        </div>
        <div className="page-actions">
          <span className="pill"><Lock size={11} /> local-only install</span>
        </div>
      </div>

      <div className="grid two-col">
        <div className="grid" style={{ alignContent: "start" }}>
          <section className="card">
            <div className="card-head">
              <Building2 size={15} />
              <h2>Company</h2>
            </div>
            <div className="card-pad detail-grid">
              <Fact k="Legal name" v={info.data?.company ?? "This installation"} />
              <Fact k="Timezone" v="Asia/Jakarta" />
              <Fact k="Currency" v="IDR · integer sen" />
              <Fact k="Role model" v="one hr_operator role" />
            </div>
          </section>

          <HolidayCard />

          <ProviderCard />

          <section className="card">
            <div className="card-head">
              <Users size={15} />
              <h2>Operators</h2>
              <span className="sub">same permissions, separate names</span>
              <button className="btn sm" style={{ marginLeft: "auto" }} onClick={() => setOperatorOpen(true)} disabled={(operators.data ?? []).length >= 3}>
                <Plus size={13} /> Add operator
              </button>
            </div>
            {(operators.data ?? []).map((operator) => (
              <div className="list-row" key={operator.id}>
                <span className="icon-box"><KeyRound size={15} /></span>
                <div className="grow">
                  <div className="title">{operator.display_name}</div>
                  <div className="meta">@{operator.username} · {operator.role}</div>
                </div>
                <StatusPill tone={operator.active ? "ok" : "bad"} label={operator.active ? "active" : "disabled"} />
                <span className="small faint">{formatDateTime(operator.created_at)}</span>
                {operator.active ? (
                  <button
                    className="btn ghost sm"
                    onClick={async () => {
                      const password = window.prompt(`Password for ${session.display_name}, to disable @${operator.username}`);
                      if (!password) return;
                      try {
                        await command("disable_operator", { operator_id: operator.id, current_password: password });
                        await queryClient.invalidateQueries({ queryKey: ["operators"] });
                      } catch (caught) {
                        setComplianceError(message(caught));
                      }
                    }}
                  >
                    Disable
                  </button>
                ) : null}
              </div>
            ))}
            <div className="card-pad small muted">
              Up to three HR operators share one role. Every audit entry records which person acted.
              There is no admin, manager, finance, employee, or candidate login.
            </div>
          </section>

          <section className="card">
            <div className="card-head">
              <ShieldCheck size={15} />
              <h2>Audit chain</h2>
              <span className="sub">SHA-256 · append-only</span>
            </div>
            <div className="card-pad grid" style={{ gap: 10 }}>
              <div className="row">
                <button className="btn" onClick={verify} disabled={busy}>
                  Verify chain
                </button>
                <span className="small faint">Runs on demand and on unlock.</span>
              </div>
              {verifyResult ? (
                <div className="notice">
                  <CheckCircle2 size={15} />
                  <div>
                    Verified {verifyResult.entries} entries.
                    <div className="mono" style={{ marginTop: 3 }}>
                      head {verifyResult.head_hash?.slice(0, 24)}…
                    </div>
                  </div>
                </div>
              ) : null}
              {verifyError ? <ErrorBox>{verifyError}</ErrorBox> : null}
              <div className="row" style={{ gap: 8 }}>
                <input
                  value={exportPath}
                  onChange={(event) => setExportPath(event.target.value)}
                  placeholder="audit-export.json"
                  aria-label="Audit export path"
                  style={{ flex: 1, height: 34, border: "1px solid var(--line)", borderRadius: 8, padding: "0 10px" }}
                />
                <button
                  className="btn sm"
                  disabled={busy || !exportPath}
                  onClick={async () => {
                    setBusy(true);
                    setExportResult(null);
                    try {
                      const size = await command<number>("export_audit", { path: exportPath, limit: null });
                      setExportResult(`Exported ${(size / 1024).toFixed(1)} KB to ${exportPath}`);
                    } catch (caught) {
                      setExportResult(
                        typeof caught === "object" && caught && "message" in caught
                          ? String((caught as { message: unknown }).message)
                          : String(caught),
                      );
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  Export audit JSON
                </button>
              </div>
              {exportResult ? <div className="small muted">{exportResult}</div> : null}
              <div className="small muted">
                Each entry hashes its content and the previous hash. A changed row invalidates every
                later hash. Audit rows survive erasure and payroll retention.
              </div>
            </div>
          </section>

          <section className="card">
            <div className="card-head">
              <HardDriveDownload size={15} />
              <h2>Backup</h2>
              <span className="sub">Database + documents + key, hashed</span>
            </div>
            <div className="card-pad grid" style={{ gap: 10 }}>
              <Field label="Backup path" hint={isDesktop ? "One encrypted archive with the database, documents, and key." : "Browser preview does not write a file."}>
                <input value={backupPath} onChange={(event) => setBackupPath(event.target.value)} />
              </Field>
              <button className="btn" onClick={backup} disabled={busy || !backupPath}>
                Create encrypted backup set
              </button>
              {backupResult ? <div className="small muted">{backupResult}</div> : null}
            </div>
          </section>

          <LegacyImportCard />
        </div>

        <aside className="grid" style={{ alignContent: "start" }}>
          <section className="card">
            <div className="card-head">
              <Database size={15} />
              <h2>Statutory rate tables</h2>
              <span className="sub">{verifiedRequired}/7 verified</span>
            </div>
            {(tables.data ?? []).length === 0 ? (
              <div className="card-pad small muted">
                No rate tables yet. Payroll refuses to compute until the seven required tables are
                entered, effective-dated, and verified against a source.
              </div>
            ) : (
              <table className="table">
                <thead>
                  <tr><th scope="col">Kind</th><th scope="col">Effective</th><th scope="col">Status</th></tr>
                </thead>
                <tbody>
                  {(tables.data ?? []).map((table) => (
                    <tr key={table.id}>
                      <td>{table.kind.replaceAll("_", " ")}</td>
                      <td className="small">{table.effective_from}</td>
                      <td><StatusPill tone={table.verified ? "ok" : "warn"} label={table.verified ? "verified" : "unverified"} /></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </section>

          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>Security posture</div>
            <div className="grid" style={{ gap: 9, marginTop: 10 }}>
              <SecurityRow label="Local login + app lock" enabled />
              <SecurityRow label="Re-auth for payroll, erasure, rejection" enabled />
              <SecurityRow label="No payment execution" enabled />
              <SecurityRow label="No employee/manager logins" enabled />
              <SecurityRow label="No telemetry by default" enabled />
              <SecurityRow
                label="SQLCipher database at rest"
                enabled={isDesktop}
                note={isDesktop ? "on" : "browser preview"}
              />
              <SecurityRow
                label="Encrypted documents + backups"
                enabled={isDesktop}
                note={isDesktop ? "ChaCha20-Poly1305" : "browser preview"}
              />
              <SecurityRow
                label="Password-bound key vault"
                enabled={isDesktop}
                note={isDesktop ? "Argon2id + wrapped data key" : "browser preview"}
              />
            </div>
            <div className="notice" style={{ marginTop: 10 }}>
              <KeyRound size={15} />
              <div>
                The database and uploaded documents are encrypted with a random data key.
                Your password wraps the vault key; the 64-hex recovery key opens the
                database if the password or vault file is lost. File it offline.
              </div>
            </div>
          </section>

          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>Recovery key</div>
            <div className="small muted" style={{ marginTop: 4 }}>
              Export the 64-character key for offline storage, or re-protect the key file with the
              current Windows user. Both actions require your password.
            </div>
            <div className="row" style={{ marginTop: 10, gap: 8, flexWrap: "wrap" }}>
              <button className="btn sm" onClick={() => setRecoveryOpen(true)}>
                <KeyRound size={13} /> Manage recovery key
              </button>
              <button className="btn sm" onClick={() => setPasswordOpen(true)}>
                <Lock size={13} /> Change password
              </button>
            </div>
          </section>

          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>Appearance &amp; language</div>
            <div className="small muted" style={{ marginTop: 4 }}>
              The theme and language apply across every surface. The choice is stored locally.
            </div>
            <div className="row" style={{ marginTop: 10, gap: 10, flexWrap: "wrap" }}>
              <Field label="Theme">
                <select value={theme} onChange={(event) => setTheme(event.target.value as typeof theme)}>
                  <option value="system">System ({resolved})</option>
                  <option value="light">Light</option>
                  <option value="dark">Dark</option>
                </select>
              </Field>
              <Field label="Language">
                <select value={language} onChange={(event) => setLanguage(event.target.value as typeof language)}>
                  <option value="en">English</option>
                  <option value="id">Bahasa Indonesia</option>
                </select>
              </Field>
            </div>
          </section>

          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>Updates</div>
            <div className="small muted" style={{ marginTop: 4 }}>
              Everything works offline. No account, no subscription, no update server.
            </div>
            <UpdateChecker />
          </section>

          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>Session</div>
            <div className="small muted" style={{ marginTop: 6 }}>
              {session.display_name} · {session.role}
            </div>
            <div className="small faint" style={{ marginTop: 3 }}>
              Signed in {formatDateTime(session.started_at)}
            </div>
            <div className="small faint">
              Re-auth fresh: {session.reauth_fresh ? "yes" : "no"}
            </div>
            <form onSubmit={saveIdle} className="row" style={{ marginTop: 10, gap: 8, alignItems: "end" }}>
              <Field label="Automatic lock" hint="1–120 minutes of inactivity">
                <input
                  type="number"
                  min={1}
                  max={120}
                  value={idleMinutes}
                  disabled={idleBusy}
                  onChange={(event) => setIdleMinutes(Number(event.target.value))}
                />
              </Field>
              <button className="btn sm" type="submit" disabled={idleBusy}>
                <Lock size={13} /> Save
              </button>
            </form>
            {idleError ? <ErrorBox>{idleError}</ErrorBox> : null}
            <div className="small faint" style={{ marginTop: 6 }}>
              Inactivity closes the database and clears cached payroll, people, and documents. Ctrl+Shift+L locks immediately.
            </div>
          </section>
        </aside>
      </div>

      <div className="page-head" style={{ marginTop: 26 }}>
        <div>
          <h1 style={{ fontSize: 20 }}>Compliance</h1>
          <p>Retention, erasure, and breach response. Nothing here sends data anywhere.</p>
        </div>
      </div>
      {complianceError ? <ErrorBox>{complianceError}</ErrorBox> : null}
      <ComplianceSection onError={setComplianceError} />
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

function HolidayCard() {
  const queryClient = useQueryClient();
  const [date, setDate] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const holidays = useQuery({
    queryKey: ["public-holidays"],
    queryFn: () => command<PublicHoliday[]>("public_holidays"),
  });

  async function add(event: React.FormEvent) {
    event.preventDefault();
    if (!date || !name.trim()) return;
    setBusy(true);
    setError(null);
    try {
      await command("add_public_holiday", { date, name });
      setDate("");
      setName("");
      await queryClient.invalidateQueries({ queryKey: ["public-holidays"] });
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function remove(holiday: PublicHoliday) {
    setBusy(true);
    setError(null);
    try {
      await command("remove_public_holiday", { date: holiday.date });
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
        <h2>Public holidays</h2>
        <span className="sub">excluded from workdays, leave, and proration</span>
      </div>
      <div className="card-pad grid" style={{ gap: 10 }}>
        {(holidays.data ?? []).length === 0 ? (
          <div className="small muted">No holidays yet. Payroll, leave, and attendance share this calendar.</div>
        ) : (
          (holidays.data ?? []).map((holiday) => (
            <div className="list-row" key={holiday.date}>
              <div className="grow">
                <div className="title">{holiday.name}</div>
                <div className="meta">{holiday.date}</div>
              </div>
              <button className="btn ghost sm" onClick={() => remove(holiday)} disabled={busy}>
                Remove
              </button>
            </div>
          ))
        )}
        <form className="row" style={{ gap: 8, flexWrap: "wrap" }} onSubmit={add}>
          <input type="date" value={date} onChange={(event) => setDate(event.target.value)} aria-label="Holiday date" required />
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="Holiday name"
            aria-label="Holiday name"
            style={{ flex: 1, minWidth: 180 }}
            required
          />
          <button className="btn sm" type="submit" disabled={busy || !date || !name.trim()}>
            Add holiday
          </button>
        </form>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </div>
    </section>
  );
}

function ProviderCard() {
  const queryClient = useQueryClient();
  const [provider, setProvider] = useState("openai_compatible");
  const [baseUrl, setBaseUrl] = useState("");
  const [model, setModel] = useState("");
  const [apiKeyEnv, setApiKeyEnv] = useState("OPENAI_API_KEY");
  const [password, setPassword] = useState("");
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

  useEffect(() => {
    const value = config.data;
    if (!value) return;
    setProvider(value.provider);
    setBaseUrl(value.base_url ?? "");
    setModel(value.model);
    setApiKeyEnv(value.api_key_env);
  }, [config.data]);

  async function save(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("set_provider_config", {
        config: {
          provider,
          base_url: provider === "opencode_go" ? null : baseUrl || null,
          model,
          api_key_env: apiKeyEnv,
        },
        password,
      });
      setPassword("");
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

  async function clearProvider() {
    setBusy(true);
    setError(null);
    try {
      await command("set_provider_config", { config: null, password });
      setPassword("");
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

  return (
    <section className="card">
      <div className="card-head">
        <ShieldCheck size={15} />
        <h2>Provider</h2>
        <span className="sub">server-side configuration</span>
      </div>
      <div className="card-pad grid" style={{ gap: 10 }}>
        <div className="small muted">
          Current: {config.data ? `${config.data.provider} · ${config.data.model} · ${config.data.api_key_env}` : "offline (no provider configured)"}.
          The key itself is never stored; it is read from the environment at call time.
        </div>
        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
          <StatusPill tone={config.data ? "ok" : "neutral"} label={config.data ? "configured" : "offline"} />
          {lastCheck.data ? (
            <StatusPill tone={lastCheck.data.ok ? "ok" : "bad"} label={`last check ${lastCheck.data.code}`} />
          ) : null}
        </div>
        {lastCheck.data ? (
          <div className="small muted">
            Checked {formatDateTime(lastCheck.data.checked_at)} · {lastCheck.data.latency_ms} ms · {lastCheck.data.message}
          </div>
        ) : null}
        <form onSubmit={save} className="grid" style={{ gap: 10 }}>
          <Field label="Provider">
            <select value={provider} onChange={(event) => setProvider(event.target.value)}>
              <option value="openai_compatible">openai_compatible</option>
              <option value="openai">openai</option>
              <option value="opencode_go">opencode_go</option>
            </select>
          </Field>
          <Field label="Base URL" hint="HTTPS, or http://localhost for local models. OpenCode Go ignores this.">
            <input
              value={baseUrl}
              onChange={(event) => setBaseUrl(event.target.value)}
              placeholder="https://api.example.com/v1"
              disabled={provider === "opencode_go"}
            />
          </Field>
          <Field label="Model">
            <input value={model} onChange={(event) => setModel(event.target.value)} placeholder="model id" required />
          </Field>
          <Field label="Key environment variable">
            <select value={apiKeyEnv} onChange={(event) => setApiKeyEnv(event.target.value)}>
              <option value="OPENAI_API_KEY">OPENAI_API_KEY</option>
              <option value="OPENCODE_API_KEY">OPENCODE_API_KEY</option>
            </select>
          </Field>
          <Field label="Current password" hint="Required to change or clear the provider.">
            <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} />
          </Field>
          {error ? <ErrorBox>{error}</ErrorBox> : null}
          <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
            <button className="btn sm" type="submit" disabled={busy || !model || !password}>
              Save provider
            </button>
            <button className="btn ghost sm" type="button" onClick={testConnection} disabled={testing || !config.data}>
              {testing ? "Testing…" : "Test connection"}
            </button>
            <button
              className="btn ghost sm"
              type="button"
              onClick={clearProvider}
              disabled={busy || !config.data || !password}
            >
              Disable provider
            </button>
          </div>
        </form>
      </div>
    </section>
  );
}

function LegacyImportCard() {
  const queryClient = useQueryClient();
  const [preview, setPreview] = useState<ImportOutcome | null>(null);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<ImportOutcome | null>(null);

  async function pick() {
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
        <h2>Legacy export</h2>
        <span className="sub">frozen JSON, audited</span>
      </div>
      <div className="card-pad grid" style={{ gap: 10 }}>
        <div className="small muted">
          Import an export from the previous edition. A pre-import backup set is written first;
          re-running the same file is idempotent.
        </div>
        <button className="btn sm" type="button" onClick={pick} disabled={busy || !isDesktop}>
          Choose export…
        </button>
        {!isDesktop ? <div className="small faint">File picking is available in the desktop app.</div> : null}
        {preview ? (
          <form onSubmit={commit} className="grid" style={{ gap: 10 }}>
            <div className="small">
              {preview.tables.reduce((sum, table) => sum + table.inserted, 0)} row(s) ready to import ·{" "}
              {preview.skipped_tables.length} skipped table(s)
            </div>
            {preview.tables.map((table) => (
              <div key={table.table} className="small muted">
                {table.table}: {table.inserted} inserted, {table.skipped} skipped
                {table.errors.length > 0 ? ` — ${table.errors.join("; ")}` : ""}
              </div>
            ))}
            <Field label="Current password" hint="Required before writing imported records.">
              <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} />
            </Field>
            <button className="btn primary sm" type="submit" disabled={busy || !password}>
              {busy ? "Importing…" : "Import this export"}
            </button>
          </form>
        ) : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {result ? (
          <div className="notice">
            <CheckCircle2 size={15} />
            <div>
              {result.committed ? "Import committed." : "The export has validation errors; nothing was written."}
              {result.already_imported ? " This source was already imported." : ""}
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

function UpdateChecker() {
  return (
    <div className="small muted" style={{ marginTop: 8 }}>
      Automatic updates are off in this free edition — there is no hosted update server and no
      telemetry. To upgrade, install a newer build from the same source you got this one.
      Your database and audit chain stay compatible.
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
  const [displayName, setDisplayName] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [current, setCurrent] = useState("");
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
      title="Add an HR operator"
      subtitle="Same role and permissions. The audit chain records which person acted."
      onClose={onClose}
    >
      <form className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <Field label="Display name"><input value={displayName} onChange={(event) => setDisplayName(event.target.value)} required autoFocus /></Field>
        <Field label="Username"><input value={username} onChange={(event) => setUsername(event.target.value)} autoComplete="off" required /></Field>
        <Field label="Their password" hint="At least 12 characters."><input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoComplete="new-password" required /></Field>
        <Field label="Confirm their password"><input type="password" value={confirm} onChange={(event) => setConfirm(event.target.value)} autoComplete="new-password" required /></Field>
        <Field label="Your password" hint="Confirms the operator add and wraps the vault for the new account."><input type="password" value={current} onChange={(event) => setCurrent(event.target.value)} autoComplete="current-password" required /></Field>
        {mismatch ? <div className="small" style={{ color: "var(--danger)" }}>Passwords do not match.</div> : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        <button className="btn primary" type="submit" disabled={busy || !displayName || !username || password.length < 12 || confirm !== password || !current}>
          {busy ? "Adding…" : "Add operator"}
        </button>
      </form>
    </Modal>
  );
}

function ChangePasswordModal({ onClose }: { onClose: () => void }) {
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
      setNotice("Password changed. The recovery key is unchanged.");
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
    <Modal title="Change password" subtitle="Rewraps the key vault; the database key and recovery key stay the same." onClose={onClose}>
      <form className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <Field label="Current password">
          <input type="password" value={current} onChange={(event) => setCurrent(event.target.value)} autoComplete="current-password" required />
        </Field>
        <Field label="New password" hint="At least 12 characters.">
          <input type="password" value={next} onChange={(event) => setNext(event.target.value)} autoComplete="new-password" required />
        </Field>
        <Field label="Confirm new password">
          <input type="password" value={confirm} onChange={(event) => setConfirm(event.target.value)} autoComplete="new-password" required />
        </Field>
        {mismatch ? <div className="small" style={{ color: "var(--danger)" }}>Passwords do not match.</div> : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {notice ? <div className="small muted">{notice}</div> : null}
        <button className="btn primary" type="submit" disabled={busy || next.length < 12 || confirm !== next || !current}>
          {busy ? "Changing…" : "Change password"}
        </button>
      </form>
    </Modal>
  );
}

function SecurityRow({ label, enabled, note }: { label: string; enabled: boolean; note?: string }) {
  return (
    <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
      <span className="row small" style={{ gap: 7 }}>
        {enabled ? <CheckCircle2 size={13} style={{ color: "var(--success)" }} /> : <Lock size={13} className="faint" />}
        {label}
      </span>
      <span className="small faint">{note ?? (enabled ? "on" : "off")}</span>
    </div>
  );
}

function message(caught: unknown): string {
  if (typeof caught === "object" && caught && "message" in caught) {
    return String((caught as { message: unknown }).message);
  }
  return String(caught);
}


function RecoveryKeyModal({ onClose }: { onClose: () => void }) {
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
        "Data key rotated. The old recovery key no longer works; store this new one before closing.",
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
      setNotice("Recovery key copied. The clipboard is cleared in 60 seconds.");
      window.setTimeout(() => {
        void navigator.clipboard.writeText("").catch(() => undefined);
      }, 60_000);
    } catch {
      setNotice("Copy failed; select the key text and copy it manually.");
    }
  }

  return (
    <Modal
      title="Recovery key"
      subtitle="Anyone with this key and the database can read the data. Store it offline."
      onClose={onClose}
    >
      <form className="grid" style={{ gap: 12 }} onSubmit={exportKey}>
        <Field label="Your password" hint="Required before the key can be shown or rotated.">
          <input
            type="password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            autoComplete="current-password"
            required
          />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {notice ? <div className="small muted">{notice}</div> : null}
        {key ? (
          <div className="grid" style={{ gap: 6 }}>
            <div className="small" style={{ fontWeight: 600 }}>Recovery key</div>
            <div className="row" style={{ gap: 6 }}>
              <input readOnly value={key} className="mono" aria-label="Recovery key" />
              <button className="btn sm" type="button" onClick={copyKey}>
                Copy
              </button>
            </div>
            <div className="small faint">
              Keep this in a password manager or offline safe. It is the only way to open the data
              if this Windows user or machine is lost.
            </div>
          </div>
        ) : null}
        <div className="row" style={{ gap: 8 }}>
          <button className="btn primary" type="submit" disabled={busy || !password}>
            {busy ? "Checking…" : "Show recovery key"}
          </button>
        </div>
        <div className="notice" style={{ marginTop: 4 }}>
          <ShieldCheck size={15} />
          <div className="grid" style={{ gap: 8 }}>
            <div>
              <div style={{ fontWeight: 600 }}>Rotate the data key</div>
              <div className="small muted" style={{ marginTop: 2 }}>
                Rekeys the database and re-encrypts every document. The old recovery key stops
                working immediately. A sealed journal lets an interrupted rotation resume on the
                next launch.
              </div>
            </div>
            <label className="row small" style={{ gap: 7 }}>
              <input
                type="checkbox"
                checked={rotateConfirmed}
                onChange={(event) => setRotateConfirmed(event.target.checked)}
              />
              I understand the old recovery key will stop working.
            </label>
            <button
              className="btn sm"
              type="button"
              disabled={busy || !password || !rotateConfirmed}
              onClick={rotateDataKey}
              style={{ width: "fit-content" }}
            >
              Rotate data key
            </button>
          </div>
        </div>
      </form>
    </Modal>
  );
}
