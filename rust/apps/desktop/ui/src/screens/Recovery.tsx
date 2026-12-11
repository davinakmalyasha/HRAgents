import { useState } from "react";
import { ArrowRight, KeyRound, ShieldCheck } from "lucide-react";
import { command, isDesktop } from "../api";
import type { SessionView } from "../types";
import { ErrorBox, Field, errorMessage, PasswordField } from "../components/ui";
import { useT } from "../i18n";

export function Recovery({
  onRecovered,
  interruptedSnapshot = null,
}: {
  onRecovered: (session: SessionView) => void;
  interruptedSnapshot?: string | null;
}) {
  const t = useT();
  const [key, setKey] = useState("");
  const [username, setUsername] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [enroll, setEnroll] = useState(false);
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [archive, setArchive] = useState("");
  const [restoreBusy, setRestoreBusy] = useState(false);
  const [restoreNotice, setRestoreNotice] = useState<string | null>(null);
  const [restoreError, setRestoreError] = useState<string | null>(null);
  const [repairBusy, setRepairBusy] = useState(false);
  const [repairNotice, setRepairNotice] = useState<string | null>(null);
  const [repairError, setRepairError] = useState<string | null>(null);

  const normalizedKey = key.replace(/[\s-]/g, "").toLowerCase();
  const validKey = normalizedKey.length === 64;
  const mismatch = confirm.length > 0 && confirm !== password;

  async function browse() {
    if (restoreBusy) return;
    // Desktop restores consume a dialog-approved, single-use path: the
    // operator picks the archive here, the path is displayed read-only,
    // and Restore then uses exactly that approved path. (Previously the
    // button required typed text, then silently discarded it and opened
    // the picker behind the disabled-looking form.)
    try {
      const picked = await command<string | null>("pick_open_file", {
        filter_name: "HRAgents backup",
        extension: "hrbackup",
      });
      if (picked) setArchive(picked);
    } catch (caught) {
      setRestoreError(errorMessage(caught));
    }
  }

  async function restore(event: React.FormEvent) {
    event.preventDefault();
    if (restoreBusy) return;
    setRestoreBusy(true);
    setRestoreError(null);
    setRestoreNotice(null);
    try {
      const outcome = await command<{ snapshot_path: string; audit_entries: number; documents: number }>(
        "restore_backup_set",
        { archive, recovery_key: normalizedKey },
      );
      setRestoreNotice(
        t("recovery_restore_notice", {
          entries: outcome.audit_entries,
          documents: outcome.documents,
          path: outcome.snapshot_path,
        }),
      );
    } catch (caught) {
      // The single-use dialog approval was consumed by the attempt:
      // clear the path so a retry cannot silently reuse a stale approval.
      setArchive("");
      setRestoreError(errorMessage(caught));
    } finally {
      setRestoreBusy(false);
    }
  }

  async function repair(event: React.FormEvent) {
    event.preventDefault();
    if (repairBusy) return;
    setRepairBusy(true);
    setRepairError(null);
    setRepairNotice(null);
    try {
      const restored = await command<string[]>("repair_interrupted_restore", {
        recovery_key: normalizedKey,
      });
      setRepairNotice(
        restored.length > 0
          ? t("recovery_repair_notice", { members: restored.join(", ") })
          : t("recovery_repair_nothing"),
      );
    } catch (caught) {
      setRepairError(errorMessage(caught));
    } finally {
      setRepairBusy(false);
    }
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (busy) return;
    if (mismatch) {
      setError(t("login_passwords_mismatch"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const session = await command<SessionView>(
        enroll ? "recover_enroll_operator" : "recover_with_key",
        {
          key: normalizedKey,
          username,
          display_name: displayName,
          password,
        },
      );
      onRecovered(session);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="login">
      <aside className="login-brand">
        <div>
          <div className="row" style={{ gap: 10 }}>
            <span className="brand-mark" style={{ background: "var(--surface)", color: "var(--ink)" }}>
              HR
            </span>
            <div>
              <div style={{ fontWeight: 650 }}>HRAgents</div>
              <div style={{ fontSize: 11, color: "var(--on-dark-muted)" }}>{t("login_desktop_edition")}</div>
            </div>
          </div>
          <h2 style={{ marginTop: 64 }}>{t("recovery_heading")}</h2>
          <p>{t("recovery_body")}</p>
          <div className="login-points">
            <div className="login-point">
              <KeyRound size={17} />
              <span>{t("recovery_point_key")}</span>
            </div>
            <div className="login-point">
              <ShieldCheck size={17} />
              <span>{t("recovery_point_audit")}</span>
            </div>
          </div>
        </div>
        <div className="small" style={{ color: "var(--on-dark-muted)" }}>
          {t("login_license")}
        </div>
      </aside>

      <main className="login-form-wrap">
        <div className="login-form">
          <div className="row" style={{ justifyContent: "space-between", marginBottom: 22 }}>
            <span className="pill">
              <KeyRound size={11} /> {t("recovery_mode")}
            </span>
            {!isDesktop ? <span className="preview-badge">{t("login_browser_preview")}</span> : null}
          </div>
          <h1>{t("recovery_title")}</h1>
          <p className="lede">{t("recovery_lede")}</p>

          {interruptedSnapshot ? (
            <div className="card card-pad" style={{ marginBottom: 16, borderColor: "var(--warning)" }}>
              <div style={{ fontWeight: 620 }}>{t("recovery_repair_title")}</div>
              <div className="small muted" style={{ marginTop: 3 }}>
                {t("recovery_repair_body", { path: interruptedSnapshot })}
              </div>
              <form className="grid" style={{ gap: 8, marginTop: 10 }} onSubmit={repair}>
                <div className="small faint">{t("recovery_repair_hint")}</div>
                <button className="btn sm" type="submit" disabled={repairBusy || !validKey}>
                  {repairBusy ? t("recovery_repairing") : t("recovery_repair_button")}
                </button>
                {repairNotice ? <div className="small" style={{ color: "var(--success)" }}>{repairNotice} <button className="btn sm" type="button" onClick={() => window.location.reload()}>{t("common_reload")}</button></div> : null}
                {repairError ? <ErrorBox>{repairError}</ErrorBox> : null}
              </form>
            </div>
          ) : null}

          <form onSubmit={submit} className="grid" style={{ gap: 10 }}>
          <Field label={t("recovery_key")} hint={t("recovery_key_hint")}>
            <input
              value={key}
              onChange={(event) => setKey(event.target.value)}
              className="mono"
              autoComplete="off"
              spellCheck={false}
              maxLength={96}
              placeholder="0123456789abcdef…"
              aria-label={t("recovery_key")}
              required
            />
          </Field>
          <label className="row small" style={{ gap: 8 }}>
            <input type="checkbox" checked={enroll} onChange={(event) => setEnroll(event.target.checked)} />
            {t("recovery_enroll")}
          </label>
          <Field label={t("common_username")}>
            <input
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              autoComplete="username"
              required
            />
          </Field>
          {enroll ? (
            <Field label={t("recovery_display_name")}>
              <input value={displayName} onChange={(event) => setDisplayName(event.target.value)} required />
            </Field>
          ) : null}
          <Field label={t("common_new_password")} hint={t("recovery_new_password_hint")}>
            <PasswordField
              value={password}
              onChange={setPassword}
              autoComplete="new-password"
              required
            />
          </Field>
          <Field label={t("recovery_confirm_new_password")}>
            <PasswordField
              value={confirm}
              onChange={setConfirm}
              autoComplete="new-password"
              required
            />
          </Field>
          {mismatch ? <div className="small" style={{ color: "var(--danger)" }}>{t("login_passwords_mismatch")}</div> : null}

          {error ? <ErrorBox>{error}</ErrorBox> : null}

          <button
            className="btn primary"
            type="submit"
            disabled={busy || !validKey || !username.trim() || (enroll && !displayName.trim()) || password.length < 12 || confirm !== password}
            style={{ width: "100%", marginTop: 16 }}
          >
            {busy ? t("recovery_recovering") : enroll ? t("recovery_enroll_sign_in") : t("recovery_recover_sign_in")}
            <ArrowRight size={15} />
          </button>
          </form>

          <div className="card card-pad" style={{ marginTop: 16 }}>
            <div style={{ fontWeight: 620 }}>{t("recovery_restore_title")}</div>
            <div className="small muted" style={{ marginTop: 3 }}>
              {t("recovery_restore_body")}
            </div>
            <form className="grid" style={{ gap: 8, marginTop: 10 }} onSubmit={restore}>
              <Field label={t("recovery_backup_path")} hint={isDesktop ? t("recovery_backup_path_hint") : undefined}>
                <input
                  value={archive}
                  onChange={(event) => setArchive(event.target.value)}
                  readOnly={isDesktop}
                  placeholder="D:\Backups\hragents-auto-2026-11-24.hrbackup"
                />
              </Field>
              {isDesktop ? (
                <div>
                  <button className="btn sm" type="button" onClick={() => void browse()} disabled={restoreBusy}>
                    {t("recovery_browse_backup")}
                  </button>
                </div>
              ) : null}
              <button className="btn sm" type="submit" disabled={restoreBusy || !archive.trim() || !validKey}>
                {restoreBusy ? t("recovery_restoring") : t("recovery_restore_button")}
              </button>
              {restoreNotice ? <div className="small" style={{ color: "var(--success)" }}>{restoreNotice} <button className="btn sm" type="button" onClick={() => window.location.reload()}>{t("common_reload")}</button></div> : null}
              {restoreError ? <ErrorBox>{restoreError}</ErrorBox> : null}
            </form>
          </div>

          <div className="login-foot">
            {t("recovery_foot_before")}{" "}
            <span className="mono">{username || t("recovery_foot_account")}</span> {t("recovery_foot_after")}
          </div>
        </div>
      </main>
    </div>
  );
}
