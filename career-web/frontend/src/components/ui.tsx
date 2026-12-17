import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Link } from "../router";

// ---------------------------------------------------------------------------
// Toasts: tiny context, no store dependency. Action toasts (SW update) stay
// until dismissed; plain ones auto-dismiss after 5s.
// ---------------------------------------------------------------------------

export interface ToastAction {
  label: string;
  onClick: () => void;
}

interface ToastItem {
  id: number;
  kind: "ok" | "error" | "info";
  message: string;
  action?: ToastAction;
}

interface ToastApi {
  show: (kind: ToastItem["kind"], message: string, action?: ToastAction) => void;
  success: (message: string) => void;
  error: (message: string) => void;
}

const ToastContext = createContext<ToastApi | null>(null);

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const show = useCallback(
    (kind: ToastItem["kind"], message: string, action?: ToastAction) => {
      const id = nextId.current;
      nextId.current += 1;
      setToasts((prev) => [...prev.slice(-2), { id, kind, message, action }]);
      if (!action) {
        window.setTimeout(() => dismiss(id), 5000);
      }
    },
    [dismiss],
  );

  const success = useCallback((message: string) => show("ok", message), [show]);
  const error = useCallback((message: string) => show("error", message), [show]);

  const value = useMemo<ToastApi>(() => ({ show, success, error }), [show, success, error]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      <div className="toast-stack" aria-live="polite" aria-atomic="false">
        {toasts.map((toast) => (
          <div key={toast.id} className={`toast toast-${toast.kind}`} role="status">
            <span className="toast-message">{toast.message}</span>
            {toast.action ? (
              <button
                type="button"
                className="toast-action"
                onClick={() => {
                  toast.action?.onClick();
                  dismiss(toast.id);
                }}
              >
                {toast.action.label}
              </button>
            ) : null}
            <button
              type="button"
              className="toast-close"
              aria-label="Tutup pemberitahuan"
              onClick={() => dismiss(toast.id)}
            >
              ×
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): ToastApi {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error("useToast harus dipakai di dalam ToastProvider");
  return ctx;
}

// ---------------------------------------------------------------------------
// Shared states: skeleton, empty, error+retry, progress, login prompt.
// ---------------------------------------------------------------------------

export function SkeletonCards({ count = 6 }: { count?: number }) {
  return (
    <div className="job-grid" aria-busy="true" aria-label="Memuat…">
      {Array.from({ length: count }, (_, i) => (
        <article key={i} className="job-card skeleton-card" aria-hidden="true">
          <div className="skeleton skeleton-title" />
          <div className="skeleton skeleton-line" />
          <div className="skeleton skeleton-line short" />
          <div className="skeleton skeleton-btn" />
        </article>
      ))}
    </div>
  );
}

export function SkeletonPanel({ lines = 4 }: { lines?: number }) {
  return (
    <div className="card skeleton-panel" aria-busy="true" aria-label="Memuat…">
      {Array.from({ length: lines }, (_, i) => (
        <div key={i} className={`skeleton skeleton-line${i === lines - 1 ? " short" : ""}`} />
      ))}
    </div>
  );
}

export function EmptyState({
  title,
  text,
  children,
}: {
  title: string;
  text?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="empty-state card">
      <h3>{title}</h3>
      {text ? <p>{text}</p> : null}
      {children}
    </div>
  );
}

export function ErrorState({
  title = "Gagal memuat data",
  message,
  onRetry,
}: {
  title?: string;
  message: string;
  onRetry: () => void;
}) {
  return (
    <div className="empty-state card" role="alert">
      <h3>{title}</h3>
      <p>{message}</p>
      <button type="button" className="btn" onClick={onRetry}>
        Coba lagi
      </button>
    </div>
  );
}

export function ProgressBar({ pct, label }: { pct: number; label: string }) {
  const clamped = Math.max(0, Math.min(100, Math.round(pct)));
  return (
    <div
      className="progress"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={clamped}
    >
      <div className="progress-fill" style={{ width: `${clamped}%` }} />
    </div>
  );
}

export function LoginPrompt({
  next,
  title = "Silakan masuk terlebih dahulu",
  text = "Masuk untuk melanjutkan.",
}: {
  next: string;
  title?: string;
  text?: string;
}) {
  const encoded = encodeURIComponent(next);
  return (
    <EmptyState title={title} text={text}>
      <p className="row-actions">
        <Link className="btn" to={`/login?next=${encoded}`}>
          Masuk
        </Link>
        <Link className="btn ghost" to={`/register?next=${encoded}`}>
          Daftar akun
        </Link>
      </p>
    </EmptyState>
  );
}

export function FieldError({ id, message }: { id: string; message?: string }) {
  if (!message) return null;
  return (
    <p className="field-error" id={id} role="alert">
      {message}
    </p>
  );
}
