import { useEffect, useRef, useState } from "react";
import { ArrowRight, CheckCircle2, Copy, Download, KeyRound, ShieldCheck } from "lucide-react";
import { command, isDesktop } from "../api";
import type { AuditAnchorStatus, SessionView } from "../types";
import { ErrorBox, Field, errorMessage, PasswordField } from "../components/ui";
import { RepairAnchorModal } from "../components/AuditAnchor";
import { useT } from "../i18n";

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
  const t = useT();
  const [companyName, setCompanyName] = useState(company ?? "");
  const [operatorName, setOperatorName] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recoveryKey, setRecoveryKey] = useState<string | null>(null);
  const [recoveryFetchFailed, setRecoveryFetchFailed] = useState(false);
  const [pendingSession, setPendingSession] = useState<SessionView | null>(null);
  const [keyFiled, setKeyFiled] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);
  const [anchorStatus, setAnchorStatus] = useState<AuditAnchorStatus | null>(null);
  const clipboardTimer = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (clipboardTimer.current !== null) window.clearTimeout(clipboardTimer.current);
    },
    [],
  );

  const mismatch = setupRequired && confirm.length > 0 && confirm !== password;
  const setupBlocked =
    setupRequired &&
    (recoveryFetchFailed ||
      companyName.trim().length < 2 ||
      operatorName.trim().length < 2 ||
      username.trim().length < 2 ||
      password.length < 12 ||
      confirm !== password);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (busy) return;
    // Setup already succeeded server-side; the recovery-key retry owns
    // the next step. Never rerun setup_first_run from here.
    if (setupRequired && recoveryFetchFailed) return;
    if (mismatch) {
      setError(t("login_passwords_mismatch"));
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
        } catch (caught) {
          // Setup already succeeded server-side: retrying the whole form
          // would rerun setup against E_ALREADY_SETUP. Keep the session
          // and offer a dedicated recovery-key retry instead.
          setPendingSession(session);
          setRecoveryFetchFailed(true);
          setError(
            `${t("login_recovery_error")} ${
              errorMessage(caught)
            }`,
          );
        }
      } else {
        onSignedIn(session);
      }
    } catch (caught) {
      const code = typeof caught === "object" && caught && "code" in caught
        ? String((caught as { code: unknown }).code)
        : "";
      if (!setupRequired && code === "E_AUDIT_ANCHOR") {
        try {
          const status = await command<AuditAnchorStatus>("inspect_audit_anchor", { username, password });
          setAnchorStatus(status);
          setError(t("anchor_login_prompt"));
        } catch (inspectError) {
          setError(errorMessage(inspectError));
        }
      } else {
        setError(errorMessage(caught));
      }
    } finally {
      setBusy(false);
    }
  }

  async function copyKey() {
    if (!recoveryKey) return;
    try {
      await navigator.clipboard.writeText(recoveryKey);
      setCopied(t("login_key_copied"));
      if (clipboardTimer.current !== null) window.clearTimeout(clipboardTimer.current);
      const copiedKey = recoveryKey;
      clipboardTimer.current = window.setTimeout(() => {
        clipboardTimer.current = null;
        // Clear only if the clipboard still holds the key we copied:
        // anything the operator copied since is theirs, not ours to wipe.
        void (async () => {
          try {
            const current = await navigator.clipboard.readText();
            if (current === copiedKey) {
              await navigator.clipboard.writeText("");
            }
          } catch {
            // Clipboard read/write denied: leave it alone.
          }
        })();
      }, 60_000);
    } catch {
      setCopied(t("login_copy_failed"));
    }
  }

  function downloadKey() {
    if (!recoveryKey) return;
    const body = [
      t("login_recovery_file_title"),
      "",
      groupedKey(recoveryKey),
      "",
      t("login_recovery_file_body"),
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
                <div style={{ fontSize: 11, color: "var(--on-dark-muted)" }}>{t("login_desktop_edition")}</div>
              </div>
            </div>
            <h2 style={{ marginTop: 64 }}>{t("login_file_key_heading")}</h2>
            <p>{t("login_file_key_body")}</p>
            <div className="login-points">
              <div className="login-point">
                <KeyRound size={17} />
                <span>{t("login_key_shape")}</span>
              </div>
              <div className="login-point">
                <ShieldCheck size={17} />
                <span>{t("login_key_loss")}</span>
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
              <span className="pill"><KeyRound size={11} /> {t("login_setup_key_pill")}</span>
            </div>
            <h1>{t("login_store_key_heading")}</h1>
            <p className="lede">{t("login_store_key_lede")}</p>
            <div className="notice" style={{ marginBottom: 14 }}>
              <ShieldCheck size={15} />
              <div className="mono" style={{ wordBreak: "break-all", fontSize: 13 }}>
                {groupedKey(recoveryKey)}
              </div>
            </div>
            <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
              <button className="btn sm" type="button" onClick={copyKey}>
                <Copy size={13} /> {t("login_copy_key")}
              </button>
              <button className="btn sm" type="button" onClick={downloadKey}>
                <Download size={13} /> {t("login_download_txt")}
              </button>
            </div>
            {copied ? <div className="small muted" style={{ marginTop: 8 }}>{copied}</div> : null}
            <label className="row small" style={{ gap: 8, marginTop: 16 }}>
              <input type="checkbox" checked={keyFiled} onChange={(event) => setKeyFiled(event.target.checked)} />
              {t("login_key_stored")}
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
              {t("login_enter")} <ArrowRight size={15} />
            </button>
            <div className="login-foot">
              {t("login_reveal_hint")}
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
              <div style={{ fontSize: 11, color: "var(--on-dark-muted)" }}>{t("login_desktop_edition")}</div>
            </div>
          </div>
          <h2 style={{ marginTop: 64 }}>
            {t("login_hero_heading")}
          </h2>
          <p>{t("login_hero_body")}</p>
          <div className="login-points">
            <div className="login-point">
              <ShieldCheck size={17} />
              <span>{t("login_point_named_action")}</span>
            </div>
            <div className="login-point">
              <KeyRound size={17} />
              <span>{t("login_point_password")}</span>
            </div>
            <div className="login-point">
              <CheckCircle2 size={17} />
              <span>{t("login_point_limits")}</span>
            </div>
          </div>
        </div>
        <div className="small" style={{ color: "var(--on-dark-muted)" }}>
          {t("login_license")}
        </div>
      </aside>

      <main className="login-form-wrap">
        <form className="login-form" onSubmit={submit}>
          <div className="row" style={{ justifyContent: "space-between", marginBottom: 22 }}>
            <span className="pill">{t("login_operator_only")}</span>
            {!isDesktop ? <span className="preview-badge">{t("login_browser_preview")}</span> : null}
          </div>
          <h1>{setupRequired ? t("login_setup_heading") : t("login_welcome")}</h1>
          <p className="lede">
            {setupRequired
              ? t("login_setup_lede")
              : t("login_sign_in_to", { company: company ?? t("login_sign_in_default") })}
          </p>
          {sessionNotice && !setupRequired ? (
            <div className="notice" style={{ marginBottom: 12 }}>
              <ShieldCheck size={15} />
              <div>{sessionNotice}</div>
            </div>
          ) : null}

          {setupRequired ? (
            <>
              <Field label={t("login_company_name")}>
                <input value={companyName} onChange={(event) => setCompanyName(event.target.value)} required />
              </Field>
              <Field label={t("login_your_name")}>
                <input value={operatorName} onChange={(event) => setOperatorName(event.target.value)} required />
              </Field>
            </>
          ) : null}

          <Field label={t("common_username")}>
            <input
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              autoComplete="username"
              required
            />
          </Field>
          <Field
            label={t("common_password")}
            hint={setupRequired ? t("login_password_hint") : undefined}
          >
            <PasswordField
              value={password}
              onChange={setPassword}
              autoComplete={setupRequired ? "new-password" : "current-password"}
              required
            />
          </Field>
          {setupRequired ? (
            <Field label={t("login_confirm_password")}>
              <PasswordField
                value={confirm}
                onChange={setConfirm}
                autoComplete="new-password"
                required
              />
            </Field>
          ) : null}
          {mismatch ? <div className="small" style={{ color: "var(--danger)" }}>{t("login_passwords_mismatch")}</div> : null}

          {setupRequired && isDesktop ? (
            <div className="notice" style={{ marginTop: 10 }}>
              <KeyRound size={15} />
              <div>
                {t("login_encryption_notice")}
              </div>
            </div>
          ) : null}

          {error ? <ErrorBox>{error}</ErrorBox> : null}

          {recoveryFetchFailed ? (
            <button
              className="btn"
              type="button"
              style={{ width: "100%", marginTop: 12 }}
              disabled={busy}
              onClick={async () => {
                setBusy(true);
                setError(null);
                try {
                  const key = await command<string>("recovery_key", { password });
                  setRecoveryKey(key);
                  setRecoveryFetchFailed(false);
                } catch (caught) {
                  setError(errorMessage(caught));
                } finally {
                  setBusy(false);
                }
              }}
            >
              <KeyRound size={15} /> {t("login_recovery_retry")}
            </button>
          ) : null}

          <button
            className="btn primary"
            type="submit"
            disabled={busy || setupBlocked}
            style={{ width: "100%", marginTop: 16 }}
          >
            {busy ? t("login_working") : setupRequired ? t("login_create_installation") : t("login_sign_in")}
            <ArrowRight size={15} />
          </button>

          {!setupRequired ? (
            <button className="btn ghost sm" type="button" style={{ width: "100%", marginTop: 8 }} onClick={onRecover}>
              {t("login_forgot_password")}
            </button>
          ) : null}

          <div className="login-foot">
            {t("login_foot_before")}
            <span className="kbd" style={{ marginLeft: 5 }}>Ctrl</span>
            <span className="kbd">Shift</span>
            <span className="kbd">L</span>.
            {!isDesktop ? ` ${t("login_browser_note")}` : null}
          </div>
        </form>
      </main>
      {anchorStatus ? (
        <RepairAnchorModal
          username={username}
          status={anchorStatus}
          onClose={() => setAnchorStatus(null)}
          onRepaired={() => {
            setAnchorStatus(null);
            setError(null);
          }}
        />
      ) : null}
    </div>
  );
}
