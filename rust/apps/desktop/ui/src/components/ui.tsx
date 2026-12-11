import { Component, cloneElement, createContext, isValidElement, useCallback, useContext, useEffect, useId, useRef, useState } from "react";
import type { ReactNode } from "react";
import { AlertTriangle, CheckCircle2, Circle, Eye, EyeOff, Info, RotateCcw, X } from "lucide-react";
import { useT } from "../i18n";
import { runtimeTranslate } from "../i18n-runtime";
import { useStatusLabel } from "../status";

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** Render-error boundary: a crashing screen shows a recoverable notice
 *  (with retry) instead of a blank window. Parents key it by surface so
 *  navigating away always resets it. */
export class ErrorBoundary extends Component<
  { children: ReactNode; title: string; retryLabel: string },
  { error: Error | null }
> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error): { error: Error } {
    return { error };
  }

  componentDidCatch(error: Error): void {
    // eslint-disable-next-line no-console
    console.error("render error:", error);
  }

  render(): ReactNode {
    if (this.state.error) {
      return (
        <div className="empty" role="alert" style={{ padding: 24 }}>
          <div className="notice" style={{ maxWidth: 520, margin: "0 auto" }}>
            <AlertTriangle size={15} />
            <div className="grid" style={{ gap: 8 }}>
              <div>{this.props.title}</div>
              <div className="small faint">{this.state.error.message}</div>
              <div>
                <button
                  className="btn sm"
                  type="button"
                  onClick={() => this.setState({ error: null })}
                >
                  <RotateCcw size={13} /> {this.props.retryLabel}
                </button>
              </div>
            </div>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

export function errorMessage(error: unknown): string {
  if (typeof error === "object" && error && "message" in error) {
    const message = String((error as { message: unknown }).message);
    const code = "code" in error ? String((error as { code: unknown }).code) : "";
    const key = `error_${code}`;
    let localized = code ? runtimeTranslate(key) : key;
    if (localized === key && code) {
      // Family fallback: E_PAYROLL_* → error_E_PAYROLL, so a future code
      // in a known family still gets a localized headline.
      const family = code.split("_")[1];
      if (family) {
        const familyKey = `error_E_${family}`;
        const familyText = runtimeTranslate(familyKey);
        if (familyText !== familyKey) localized = familyText;
      }
    }
    return localized !== key ? `${localized} · ${message}` : message;
  }
  return String(error);
}

/** Password input with a show/hide eye toggle. Every password, recovery-key,
 *  and passphrase field in the app uses this so the operator can verify what
 *  they typed instead of failing auth on a typo they cannot see. */
export function PasswordField({
  value,
  onChange,
  autoComplete,
  required,
  autoFocus,
  ariaLabel,
  id,
  placeholder,
}: {
  value: string;
  onChange: (value: string) => void;
  autoComplete?: string;
  required?: boolean;
  autoFocus?: boolean;
  ariaLabel?: string;
  id?: string;
  placeholder?: string;
}) {
  const t = useT();
  const [visible, setVisible] = useState(false);
  return (
    <div style={{ position: "relative" }}>
      <input
        id={id}
        type={visible ? "text" : "password"}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        autoComplete={autoComplete}
        required={required}
        autoFocus={autoFocus}
        aria-label={ariaLabel}
        placeholder={placeholder}
        style={{ width: "100%", paddingRight: 38 }}
      />
      <button
        className="btn ghost sm"
        type="button"
        onClick={() => setVisible((shown) => !shown)}
        aria-label={visible ? t("common_hide_password") : t("common_show_password")}
        title={visible ? t("common_hide_password") : t("common_show_password")}
        aria-pressed={visible}
        style={{ position: "absolute", right: 4, top: "50%", transform: "translateY(-50%)", minWidth: 30 }}
      >
        {visible ? <EyeOff size={15} /> : <Eye size={15} />}
      </button>
    </div>
  );
}

export function Avatar({ name, size = 30 }: { name: string; size?: number }) {
  const initials = name
    .split(/\s+/)
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase())
    .join("");
  return (
    <span className="avatar" style={{ width: size, height: size, fontSize: size * 0.37 }}>
      {initials}
    </span>
  );
}

export function StatusPill({
  tone = "neutral",
  label,
}: {
  tone?: "neutral" | "ok" | "warn" | "bad" | "info";
  label: string;
}) {
  const statusLabel = useStatusLabel();
  const Icon = tone === "ok" ? CheckCircle2 : tone === "warn" ? AlertTriangle : tone === "bad" ? AlertTriangle : tone === "info" ? Info : Circle;
  const neutral = tone === "neutral" || tone === "info";
  return (
    <span className={`pill ${neutral ? "" : tone}`}>
      <Icon size={11} strokeWidth={2.4} aria-hidden />
      {statusLabel(label)}
    </span>
  );
}

export function Field({
  label,
  hint,
  children,
  span = false,
  error,
}: {
  label: string;
  hint?: string;
  children: ReactNode;
  span?: boolean;
  error?: string | null;
}) {
  const autoId = useId().replaceAll(":", "");
  const hintId = hint ? `field-hint-${autoId}` : undefined;
  const errorId = error ? `field-error-${autoId}` : undefined;
  const describedBy = [hintId, errorId].filter(Boolean).join(" ") || undefined;
  return (
    <div className={`field ${span ? "span-2" : ""}`}>
      <label>
        <span className="field-label">{label}</span>
        {cloneWithId(children, autoId, describedBy, Boolean(error))}
      </label>
      {hint ? (
        <span className="hint" id={hintId}>
          {hint}
        </span>
      ) : null}
      {error ? (
        <span className="hint" id={errorId} role="alert" style={{ color: "var(--danger)" }}>
          {error}
        </span>
      ) : null}
    </div>
  );
}

function cloneWithId(
  children: ReactNode,
  id: string,
  describedBy: string | undefined,
  invalid: boolean,
): ReactNode {
  if (!isValidElement(children)) return children;
  const props = children.props as Record<string, unknown>;
  return cloneElement(children, {
    id: (props.id as string | undefined) ?? id,
    "aria-describedby": (props["aria-describedby"] as string | undefined) ?? describedBy,
    "aria-invalid": invalid || undefined,
  } as Partial<unknown> & Record<string, unknown>);
}

// Stack of mounted Modal instances (last = topmost). Only the topmost
// dialog responds to Escape/Tab so nested dialogs close one at a time.
const modalStack: object[] = [];

/** True while any Modal is mounted; global shortcut handlers (App.tsx)
 *  stay inert underneath an open dialog. */
export function anyModalOpen(): boolean {
  return modalStack.length > 0;
}

export function Modal({
  title,
  subtitle,
  onClose,
  children,
  footer,
  wide = false,
}: {
  title: string;
  subtitle?: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  wide?: boolean;
}) {
  const titleId = useId();
  const t = useT();
  const dialogRef = useRef<HTMLDivElement>(null);
  const stackIdRef = useRef<object>({});
  // Captured during render, before the effect moves focus into the dialog.
  const restoreRef = useRef<Element | null>(document.activeElement);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    // Nested dialogs (a modal opened from another modal): only the
    // topmost instance handles Escape/Tab, otherwise one Escape closed
    // every layer at once.
    modalStack.push(stackIdRef.current);
    const isTopmost = () => modalStack[modalStack.length - 1] === stackIdRef.current;
    const dialog = dialogRef.current;
    const initial =
      dialog?.querySelector<HTMLElement>("[data-autofocus]") ??
      dialog?.querySelector<HTMLElement>(
        "input:not([disabled]), select:not([disabled]), textarea:not([disabled])",
      ) ??
      dialog?.querySelector<HTMLElement>(FOCUSABLE);
    (initial ?? dialog)?.focus();

    function onKey(event: KeyboardEvent) {
      if (!isTopmost()) return;
      if (event.key === "Escape") {
        event.preventDefault();
        onCloseRef.current();
        return;
      }
      if (event.key !== "Tab" || !dialog) return;
      const items = Array.from(dialog.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
        (element) => element.offsetParent !== null,
      );
      if (items.length === 0) return;
      const first = items[0];
      const last = items[items.length - 1];
      // Focus on the dialog container/body itself (e.g. right after open,
      // before any control takes focus): pull Tab back into the trap
      // instead of letting it escape to the page behind.
      if (!items.includes(document.activeElement as HTMLElement)) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
      } else if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    }

    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      const at = modalStack.indexOf(stackIdRef.current);
      if (at >= 0) modalStack.splice(at, 1);
      const target = restoreRef.current as HTMLElement | null;
      if (target?.isConnected) target.focus();
    };
  }, []);

  return (
    <div
      className="modal-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="modal"
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        style={wide ? { width: "min(760px, 100%)" } : undefined}
      >
        <div className="modal-head">
          <div>
            <h2 id={titleId}>{title}</h2>
            {subtitle ? <div className="small muted">{subtitle}</div> : null}
          </div>
          <button
            className="btn ghost sm"
            style={{ marginLeft: "auto" }}
            onClick={onClose}
            aria-label={t("ui_close_dialog")}
          >
            <X size={16} />
          </button>
        </div>
        <div className="modal-body">{children}</div>
        {footer ? <div className="modal-foot">{footer}</div> : null}
      </div>
    </div>
  );
}

export function EmptyState({ title, body }: { title: string; body: string }) {
  return (
    <div className="empty">
      <div className="icon">
        <Circle size={18} />
      </div>
      <div style={{ fontWeight: 600, color: "var(--ink)" }}>{title}</div>
      <div className="small" style={{ marginTop: 4 }}>{body}</div>
    </div>
  );
}

export function ScoreBar({
  value,
  tone = "",
  label,
}: {
  value: number;
  tone?: "" | "ok" | "warn" | "bad";
  label?: string;
}) {
  const t = useT();
  const pct = Math.max(0, Math.min(100, value / 100));
  return (
    <div
      className={`bar ${tone}`}
      role="progressbar"
      aria-label={label ?? t("ui_score")}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(pct)}
      aria-valuetext={t("ui_percent", { value: pct.toFixed(1) })}
    >
      <span style={{ width: `${pct}%` }} />
    </div>
  );
}

export function ErrorBox({ children }: { children: ReactNode }) {
  return (
    <div className="error-text" role="alert">
      {children}
    </div>
  );
}

export function Notice({ children }: { children: ReactNode }) {
  return (
    <div className="notice">
      <Info size={15} style={{ flex: "0 0 auto", marginTop: 1 }} />
      <div>{children}</div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// Toasts: every completed action tells the operator what happened, in the
// corner, without stealing focus. Screens call useToast().push(...).
// ---------------------------------------------------------------------------

type ToastTone = "ok" | "warn" | "bad" | "info";
type ToastItem = { id: number; message: string; tone: ToastTone };

const ToastContext = createContext<(message: string, tone?: ToastTone) => void>(() => {});

export function useToast() {
  const push = useContext(ToastContext);
  return {
    push,
    ok: (message: string) => push(message, "ok"),
    error: (message: string) => push(message, "bad"),
  };
}

let toastSeq = 0;

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const t = useT();
  const timers = useRef(new Map<number, number>());
  useEffect(
    () => () => {
      for (const timer of timers.current.values()) window.clearTimeout(timer);
      timers.current.clear();
    },
    [],
  );
  const dismiss = useCallback((id: number) => {
    const timer = timers.current.get(id);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      timers.current.delete(id);
    }
    setToasts((items) => items.filter((item) => item.id !== id));
  }, []);
  const push = useCallback((message: string, tone: ToastTone = "info") => {
    const id = ++toastSeq;
    setToasts((items) => [...items.slice(-4), { id, message, tone }]);
    const timer = window.setTimeout(() => {
      timers.current.delete(id);
      setToasts((items) => items.filter((item) => item.id !== id));
    }, 5000);
    timers.current.set(id, timer);
  }, []);
  return (
    <ToastContext.Provider value={push}>
      {children}
      <div className="toast-stack" aria-live="polite">
        {toasts.map((toast) => {
          const Icon = toast.tone === "ok" ? CheckCircle2 : toast.tone === "bad" || toast.tone === "warn" ? AlertTriangle : Info;
          return (
            <div key={toast.id} className={`toast ${toast.tone}`} role="status">
              <Icon size={15} style={{ flex: "0 0 auto", marginTop: 1 }} aria-hidden />
              <span style={{ flex: 1 }}>{toast.message}</span>
              <button
                className="btn ghost sm"
                onClick={() => dismiss(toast.id)}
                aria-label={t("close")}
              >
                <X size={13} />
              </button>
            </div>
          );
        })}
      </div>
    </ToastContext.Provider>
  );
}

// ---------------------------------------------------------------------------
// ConfirmDialog / ReasonDialog: the one pattern for consequential actions.
// ReasonDialog replaces window.prompt (plaintext passwords, silent <10-char
// no-ops) with a visible reason field, optional reauth password, inline
// validation, and an honest error line.
// ---------------------------------------------------------------------------

export function ConfirmDialog({
  title,
  body,
  confirmLabel,
  danger = false,
  busy = false,
  onConfirm,
  onClose,
}: {
  title: string;
  body: ReactNode;
  confirmLabel: string;
  danger?: boolean;
  busy?: boolean;
  onConfirm: () => void;
  onClose: () => void;
}) {
  const t = useT();
  return (
    <Modal
      title={title}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} disabled={busy} data-autofocus={danger ? true : undefined}>{t("cancel")}</button>
          <button
            className={`btn ${danger ? "danger" : "primary"}`}
            onClick={onConfirm}
            disabled={busy}
            data-autofocus={danger ? undefined : true}
          >
            {confirmLabel}
          </button>
        </>
      }
    >
      <div className="small" style={{ color: "var(--ink-soft)" }}>{body}</div>
    </Modal>
  );
}

export function ReasonDialog({
  title,
  body,
  confirmLabel,
  danger = false,
  minLength = 10,
  requirePassword = false,
  reasonLabel,
  onSubmit,
  onClose,
}: {
  title: string;
  body?: ReactNode;
  confirmLabel: string;
  danger?: boolean;
  minLength?: number;
  requirePassword?: boolean;
  reasonLabel?: string;
  onSubmit: (reason: string, password: string) => Promise<void>;
  onClose: () => void;
}) {
  const t = useT();
  const [reason, setReason] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const valid = reason.trim().length >= minLength && (!requirePassword || password.length > 0);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (!valid || busy) return;
    setBusy(true);
    setError(null);
    try {
      await onSubmit(reason.trim(), password);
      onClose();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={title}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>{t("cancel")}</button>
          <button
            className={`btn ${danger ? "danger" : "primary"}`}
            form="reason-dialog-form"
            type="submit"
            disabled={busy || !valid}
          >
            {confirmLabel}
          </button>
        </>
      }
    >
      <form id="reason-dialog-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        {body ? <div className="small" style={{ color: "var(--ink-soft)" }}>{body}</div> : null}
        <Field
          label={reasonLabel ?? t("common_reason")}
          hint={t("ui_reason_min", { min: minLength })}
        >
          <textarea value={reason} onChange={(event) => setReason(event.target.value)} autoFocus rows={3} />
        </Field>
        {requirePassword ? (
          <Field label={t("offboarding_confirm_password")}>
            <PasswordField value={password} onChange={setPassword} autoComplete="current-password" />
          </Field>
        ) : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

// ---------------------------------------------------------------------------
// QueryState: loading / error / empty handled in one place so a failed query
// can never masquerade as "nothing here yet".
// ---------------------------------------------------------------------------

export function QueryState({
  isLoading,
  isError,
  error,
  onRetry,
  empty = false,
  emptyTitle,
  emptyBody,
  children,
}: {
  isLoading: boolean;
  isError?: boolean;
  error?: unknown;
  onRetry?: () => void;
  empty?: boolean;
  emptyTitle?: string;
  emptyBody?: string;
  children: ReactNode;
}) {
  const t = useT();
  if (isLoading) {
    return (
      <div className="grid" style={{ gap: 8, padding: 16 }} aria-busy="true">
        <div className="skeleton" style={{ height: 18, width: "55%" }} />
        <div className="skeleton" style={{ height: 14, width: "85%" }} />
        <div className="skeleton" style={{ height: 14, width: "70%" }} />
      </div>
    );
  }
  if (isError) {
    return (
      <div className="empty" role="alert">
        <div className="icon"><AlertTriangle size={18} /></div>
        <div style={{ fontWeight: 600, color: "var(--ink)" }}>{t("ui_query_error")}</div>
        {error ? <div className="small" style={{ marginTop: 4 }}>{errorMessage(error)}</div> : null}
        {onRetry ? (
          <button className="btn sm" style={{ marginTop: 10 }} onClick={onRetry}>
            <RotateCcw size={13} /> {t("retry")}
          </button>
        ) : null}
      </div>
    );
  }
  if (empty) {
    return <EmptyState title={emptyTitle ?? t("empty")} body={emptyBody ?? ""} />;
  }
  return <>{children}</>;
}
