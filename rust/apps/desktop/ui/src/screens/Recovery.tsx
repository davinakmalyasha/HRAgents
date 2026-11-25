import { useState } from "react";
import { ArrowRight, KeyRound, ShieldCheck } from "lucide-react";
import { command, isDesktop } from "../api";
import type { SessionView } from "../types";
import { ErrorBox, Field, errorMessage } from "../components/ui";

export function Recovery({ onRecovered }: { onRecovered: (session: SessionView) => void }) {
  const [key, setKey] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [archive, setArchive] = useState("");
  const [restoreBusy, setRestoreBusy] = useState(false);
  const [restoreNotice, setRestoreNotice] = useState<string | null>(null);
  const [restoreError, setRestoreError] = useState<string | null>(null);

  const normalizedKey = key.replace(/[\s-]/g, "").toLowerCase();
  const validKey = normalizedKey.length === 64;
  const mismatch = confirm.length > 0 && confirm !== password;

  async function restore(event: React.FormEvent) {
    event.preventDefault();
    setRestoreBusy(true);
    setRestoreError(null);
    setRestoreNotice(null);
    try {
      const outcome = await command<{ snapshot_path: string; audit_entries: number; documents: number }>(
        "restore_backup_set",
        { archive, recovery_key: normalizedKey },
      );
      setRestoreNotice(
        `Restored ${outcome.audit_entries} audit entries and ${outcome.documents} document(s). ` +
        `Pre-restore snapshot: ${outcome.snapshot_path}. Reload and sign in with the password that protected this backup.`,
      );
    } catch (caught) {
      setRestoreError(errorMessage(caught));
    } finally {
      setRestoreBusy(false);
    }
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (mismatch) {
      setError("The two passwords do not match.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const session = await command<SessionView>("recover_with_key", {
        key: normalizedKey,
        username,
        password,
      });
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
              <div style={{ fontSize: 11, color: "var(--on-dark-muted)" }}>Desktop edition</div>
            </div>
          </div>
          <h2 style={{ marginTop: 64 }}>Recover this installation.</h2>
          <p>
            The database is encrypted and the key vault cannot be opened. The
            recovery key opens the database once; the app then creates a new key
            vault protected by the password you choose here.
          </p>
          <div className="login-points">
            <div className="login-point">
              <KeyRound size={17} />
              <span>The recovery key is 64 hexadecimal characters, filed offline at setup.</span>
            </div>
            <div className="login-point">
              <ShieldCheck size={17} />
              <span>Recovery is written to the audit chain under the operator who signs in.</span>
            </div>
          </div>
        </div>
        <div className="small" style={{ color: "var(--on-dark-muted)" }}>
          Apache-2.0 · data stays encrypted on this machine
        </div>
      </aside>

      <main className="login-form-wrap">
        <div className="login-form">
          <div className="row" style={{ justifyContent: "space-between", marginBottom: 22 }}>
            <span className="pill">
              <KeyRound size={11} /> recovery mode
            </span>
            {!isDesktop ? <span className="preview-badge">Browser preview</span> : null}
          </div>
          <h1>Recover this installation</h1>
          <p className="lede">
            Enter the recovery key you stored offline, then choose a new password
            for the HR operator account. Nothing is reset and no records are replaced.
          </p>

          <form onSubmit={submit} className="grid" style={{ gap: 10 }}>
          <Field label="Recovery key" hint="64 hexadecimal characters. Spaces and dashes are ignored.">
            <input
              value={key}
              onChange={(event) => setKey(event.target.value)}
              className="mono"
              autoComplete="off"
              spellCheck={false}
              maxLength={96}
              placeholder="0123456789abcdef…"
              aria-label="Recovery key"
              required
            />
          </Field>
          <Field label="Username">
            <input
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              autoComplete="username"
              required
            />
          </Field>
          <Field label="New password" hint="At least 12 characters. This replaces the old local password.">
            <input
              type="password"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              autoComplete="new-password"
              required
            />
          </Field>
          <Field label="Confirm new password">
            <input
              type="password"
              value={confirm}
              onChange={(event) => setConfirm(event.target.value)}
              autoComplete="new-password"
              required
            />
          </Field>
          {mismatch ? <div className="small" style={{ color: "var(--danger)" }}>Passwords do not match.</div> : null}

          {error ? <ErrorBox>{error}</ErrorBox> : null}

          <button
            className="btn primary"
            type="submit"
            disabled={busy || !validKey || !username.trim() || password.length < 12 || confirm !== password}
            style={{ width: "100%", marginTop: 16 }}
          >
            {busy ? "Recovering…" : "Recover and sign in"}
            <ArrowRight size={15} />
          </button>
          </form>

          <div className="card card-pad" style={{ marginTop: 16 }}>
            <div style={{ fontWeight: 620 }}>Restore from a backup set</div>
            <div className="small muted" style={{ marginTop: 3 }}>
              Replaces this installation with a verified `.hrbackup`. The current files
              are snapshotted beside the data directory first.
            </div>
            <form className="grid" style={{ gap: 8, marginTop: 10 }} onSubmit={restore}>
              <Field label="Backup archive path">
                <input value={archive} onChange={(event) => setArchive(event.target.value)} placeholder="D:\Backups\hragents-auto-2026-11-24.hrbackup" />
              </Field>
              <button className="btn sm" type="submit" disabled={restoreBusy || !archive.trim() || !validKey}>
                {restoreBusy ? "Verifying and restoring…" : "Restore backup set"}
              </button>
              {restoreNotice ? <div className="small" style={{ color: "var(--success)" }}>{restoreNotice} <button className="btn sm" type="button" onClick={() => window.location.reload()}>Reload</button></div> : null}
              {restoreError ? <ErrorBox>{restoreError}</ErrorBox> : null}
            </form>
          </div>

          <div className="login-foot">
            The recovery key is used once. A new key vault is written for{" "}
            <span className="mono">{username || "your account"}</span> and a{" "}
            <span className="mono">security.recovered</span> audit entry is recorded.
          </div>
        </div>
      </main>
    </div>
  );
}
