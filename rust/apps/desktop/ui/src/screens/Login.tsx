import { useState } from "react";
import { ArrowRight, CheckCircle2, Copy, Download, KeyRound, ShieldCheck } from "lucide-react";
import { command, isDesktop } from "../api";
import type { SessionView } from "../types";
import { ErrorBox, Field } from "../components/ui";

function groupedKey(key: string): string {
  return key.replace(/(.{8})/g, "$1 ").trim();
}

export function Login({
  setupRequired,
  company,
  onSignedIn,
  onRecover,
  sessionNotice,
}: {
  setupRequired: boolean;
  company: string | null;
  onSignedIn: (session: SessionView) => void;
  onRecover: () => void;
  sessionNotice?: string | null;
}) {
  const [companyName, setCompanyName] = useState(company ?? "");
  const [operatorName, setOperatorName] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recoveryKey, setRecoveryKey] = useState<string | null>(null);
  const [pendingSession, setPendingSession] = useState<SessionView | null>(null);
  const [keyFiled, setKeyFiled] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);

  const mismatch = setupRequired && confirm.length > 0 && confirm !== password;
  const setupBlocked =
    setupRequired &&
    (!companyName.trim() ||
      !operatorName.trim() ||
      !username.trim() ||
      password.length < 12 ||
      confirm !== password);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (mismatch) {
      setError("The two passwords do not match.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const session = setupRequired
        ? await command<SessionView>("setup_first_run", {
            input: {
              company_name: companyName,
              operator_name: operatorName,
              username,
              password,
            },
          })
        : await command<SessionView>("login", { username, password });

      if (setupRequired) {
        // Setup just authenticated. Show the one-time recovery key before
        // entering the cockpit; the operator must acknowledge it.
        try {
          const key = await command<string>("recovery_key", { password });
          setRecoveryKey(key);
          setPendingSession(session);
        } catch {
          onSignedIn(session);
        }
      } else {
        onSignedIn(session);
      }
    } catch (caught) {
      setError(
        typeof caught === "object" && caught && "message" in caught
          ? String((caught as { message: unknown }).message)
          : String(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  async function copyKey() {
    if (!recoveryKey) return;
    try {
      await navigator.clipboard.writeText(recoveryKey);
      setCopied("Recovery key copied. Store it in a password manager or safe.");
      window.setTimeout(() => {
        void navigator.clipboard.writeText("").catch(() => undefined);
      }, 60_000);
    } catch {
      setCopied("Copy failed; select the key text and copy it manually.");
    }
  }

  function downloadKey() {
    if (!recoveryKey) return;
    const body = [
      "HRAgents recovery key",
      "",
      groupedKey(recoveryKey),
      "",
      "This 64-hex key opens the encrypted database if the Windows key wrapper",
      "or the key vault is lost. Store it offline and separately from backups.",
      "Anyone with this key and a copy of the database can read the data.",
    ].join("\n");
    const url = `data:text/plain;charset=utf-8,${encodeURIComponent(body)}`;
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = "hragents-recovery-key.txt";
    anchor.click();
  }

  if (recoveryKey && pendingSession) {
    return (
      <div className="login">
        <aside className="login-brand">
          <div>
            <div className="row" style={{ gap: 10 }}>
              <span className="brand-mark" style={{ background: "var(--surface)", color: "var(--ink)" }}>HR</span>
              <div>
                <div style={{ fontWeight: 650 }}>HRAgents</div>
                <div style={{ fontSize: 11, color: "var(--on-dark-muted)" }}>Desktop edition</div>
              </div>
            </div>
            <h2 style={{ marginTop: 64 }}>File this key before you continue.</h2>
            <p>
              This is the only break-glass key for the database. It is shown once
              here; Settings can reveal it again only with your password.
            </p>
            <div className="login-points">
              <div className="login-point">
                <KeyRound size={17} />
                <span>64 hexadecimal characters. Spaces and dashes are ignored.</span>
              </div>
              <div className="login-point">
                <ShieldCheck size={17} />
                <span>Losing the password and this key means permanent data loss.</span>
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
              <span className="pill"><KeyRound size={11} /> setup · recovery key</span>
            </div>
            <h1>Store your recovery key</h1>
            <p className="lede">
              Copy or download the key now, then file it where the company keeps
              important documents. Do not store it beside the database.
            </p>
            <div className="notice" style={{ marginBottom: 14 }}>
              <ShieldCheck size={15} />
              <div className="mono" style={{ wordBreak: "break-all", fontSize: 13 }}>
                {groupedKey(recoveryKey)}
              </div>
            </div>
            <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
              <button className="btn sm" type="button" onClick={copyKey}>
                <Copy size={13} /> Copy key
              </button>
              <button className="btn sm" type="button" onClick={downloadKey}>
                <Download size={13} /> Download .txt
              </button>
            </div>
            {copied ? <div className="small muted" style={{ marginTop: 8 }}>{copied}</div> : null}
            <label className="row small" style={{ gap: 8, marginTop: 16 }}>
              <input type="checkbox" checked={keyFiled} onChange={(event) => setKeyFiled(event.target.checked)} />
              I stored this key offline and understand it cannot be recovered.
            </label>
            <button
              className="btn primary"
              type="button"
              disabled={!keyFiled}
              style={{ width: "100%", marginTop: 16 }}
              onClick={() => {
                setRecoveryKey(null);
                setPendingSession(null);
                onSignedIn(pendingSession);
              }}
            >
              Enter HRAgents <ArrowRight size={15} />
            </button>
            <div className="login-foot">
              Settings → recovery can reveal this key again, but only with your
              password. There is no email reset.
            </div>
          </div>
        </main>
      </div>
    );
  }

  return (
    <div className="login">
      <aside className="login-brand">
        <div>
          <div className="row" style={{ gap: 10 }}>
            <span className="brand-mark" style={{ background: "var(--surface)", color: "var(--ink)" }}>HR</span>
            <div>
              <div style={{ fontWeight: 650 }}>HRAgents</div>
              <div style={{ fontSize: 11, color: "var(--on-dark-muted)" }}>Desktop edition</div>
            </div>
          </div>
          <h2 style={{ marginTop: 64 }}>
            The audit-grade HR cockpit for the HR department of one.
          </h2>
          <p>
            Hiring, onboarding, people records, leave, payroll preparation, and compliance — on your
            laptop, with a named decision behind every outcome.
          </p>
          <div className="login-points">
            <div className="login-point">
              <ShieldCheck size={17} />
              <span>Every consequential action needs an HR operator and a reason.</span>
            </div>
            <div className="login-point">
              <KeyRound size={17} />
              <span>Your password opens the encrypted database. The recovery key is the only fallback.</span>
            </div>
            <div className="login-point">
              <CheckCircle2 size={17} />
              <span>No payment execution. No employee or manager logins. One company per install.</span>
            </div>
          </div>
        </div>
        <div className="small" style={{ color: "var(--on-dark-muted)" }}>
          Apache-2.0 · data stays encrypted on this machine
        </div>
      </aside>

      <main className="login-form-wrap">
        <form className="login-form" onSubmit={submit}>
          <div className="row" style={{ justifyContent: "space-between", marginBottom: 22 }}>
            <span className="pill">HR operator only</span>
            {!isDesktop ? <span className="preview-badge">Browser preview</span> : null}
          </div>
          <h1>{setupRequired ? "Set up this installation" : "Welcome back"}</h1>
          <p className="lede">
            {setupRequired
              ? "Create the company and the first HR operator. This account is local to this laptop."
              : `Sign in to ${company ?? "your HR cockpit"}.`}
          </p>
          {sessionNotice && !setupRequired ? (
            <div className="notice" style={{ marginBottom: 12 }}>
              <ShieldCheck size={15} />
              <div>{sessionNotice}</div>
            </div>
          ) : null}

          {setupRequired ? (
            <>
              <Field label="Company name">
                <input value={companyName} onChange={(event) => setCompanyName(event.target.value)} required />
              </Field>
              <Field label="Your name">
                <input value={operatorName} onChange={(event) => setOperatorName(event.target.value)} required />
              </Field>
            </>
          ) : null}

          <Field label="Username">
            <input
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              autoComplete="username"
              required
            />
          </Field>
          <Field
            label="Password"
            hint={setupRequired ? "At least 12 characters. There is no email reset." : undefined}
          >
            <input
              type="password"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              autoComplete={setupRequired ? "new-password" : "current-password"}
              required
            />
          </Field>
          {setupRequired ? (
            <Field label="Confirm password">
              <input
                type="password"
                value={confirm}
                onChange={(event) => setConfirm(event.target.value)}
                autoComplete="new-password"
                required
              />
            </Field>
          ) : null}
          {mismatch ? <div className="small" style={{ color: "var(--danger)" }}>Passwords do not match.</div> : null}

          {setupRequired && isDesktop ? (
            <div className="notice" style={{ marginTop: 10 }}>
              <KeyRound size={15} />
              <div>
                The database is encrypted with a key wrapped by your password.
                After setup you must file the 64-hex recovery key; losing both
                means the data cannot be recovered.
              </div>
            </div>
          ) : null}

          {error ? <ErrorBox>{error}</ErrorBox> : null}

          <button
            className="btn primary"
            type="submit"
            disabled={busy || setupBlocked}
            style={{ width: "100%", marginTop: 16 }}
          >
            {busy ? "Working…" : setupRequired ? "Create installation" : "Sign in"}
            <ArrowRight size={15} />
          </button>

          {!setupRequired ? (
            <button className="btn ghost sm" type="button" style={{ width: "100%", marginTop: 8 }} onClick={onRecover}>
              Forgot password? Use the recovery key
            </button>
          ) : null}

          <div className="login-foot">
            This app holds payroll and identity data. Lock it when you step away
            <span className="kbd" style={{ marginLeft: 5 }}>Ctrl</span>
            <span className="kbd">Shift</span>
            <span className="kbd">L</span>.
            {!isDesktop ? " Browser preview uses demo data and does not touch a database." : null}
          </div>
        </form>
      </main>
    </div>
  );
}
