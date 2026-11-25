import { Suspense, lazy, useDeferredValue, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import {
  BarChart3,
  Briefcase,
  CalendarDays,
  Lock,
  LogOut,
  MessageSquare,
  Search,
  Settings as SettingsIcon,
  ShieldCheck,
  Sun,
  Users,
  Wallet,
} from "lucide-react";
import { command, isDesktop } from "./api";
import { useT } from "./i18n";
import type { StringKey } from "./i18n";
import type { AppInfo, SearchHit, SessionView, TodayView } from "./types";
import type { Surface } from "./nav";
import { Login } from "./screens/Login";

// Today is the landing surface but it is only needed after login, so it loads
// on demand like the other surfaces. Login stays in the main bundle because a
// logged-out first paint needs it immediately.
const Today = lazy(() => import("./screens/Today").then((module) => ({ default: module.Today })));
const Recovery = lazy(() =>
  import("./screens/Recovery").then((module) => ({ default: module.Recovery })),
);
import { Avatar, ErrorBox, Field, Modal } from "./components/ui";
import { VirtualList } from "./components/VirtualList";

// Landing screens stay in the main bundle; the rest load on first visit.
const Hire = lazy(() => import("./screens/Hire").then((module) => ({ default: module.Hire })));
const People = lazy(() => import("./screens/People").then((module) => ({ default: module.People })));
const Pay = lazy(() => import("./screens/Pay").then((module) => ({ default: module.Pay })));
const Attendance = lazy(() => import("./screens/Attendance").then((module) => ({ default: module.Attendance })));
const Reports = lazy(() => import("./screens/Reports").then((module) => ({ default: module.Reports })));
const Ask = lazy(() => import("./screens/Ask").then((module) => ({ default: module.Ask })));
const Settings = lazy(() => import("./screens/Settings").then((module) => ({ default: module.Settings })));

const PRELOAD: Partial<Record<Surface, () => void>> = {
  today: () => void import("./screens/Today"),
  hire: () => void import("./screens/Hire"),
  people: () => void import("./screens/People"),
  pay: () => void import("./screens/Pay"),
  attendance: () => void import("./screens/Attendance"),
  reports: () => void import("./screens/Reports"),
  ask: () => void import("./screens/Ask"),
  settings: () => void import("./screens/Settings"),
};

const NAV: { id: Surface; labelKey: StringKey; icon: typeof Sun }[] = [
  { id: "today", labelKey: "nav_today", icon: Sun },
  { id: "hire", labelKey: "nav_hire", icon: Briefcase },
  { id: "people", labelKey: "nav_people", icon: Users },
  { id: "pay", labelKey: "nav_pay", icon: Wallet },
  { id: "attendance", labelKey: "nav_attendance", icon: CalendarDays },
  { id: "reports", labelKey: "nav_reports", icon: BarChart3 },
  { id: "ask", labelKey: "nav_ask", icon: MessageSquare },
  { id: "settings", labelKey: "nav_settings", icon: SettingsIcon },
];

export function App() {
  const queryClient = useQueryClient();
  const t = useT();
  const [surface, setSurface] = useState<Surface>("today");
  const [showRecovery, setShowRecovery] = useState(false);
  const [focus, setFocus] = useState<{ surface: Surface; id: string } | null>(null);
  const [search, setSearch] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const gPrefix = useRef<number | null>(null);
  const hadSession = useRef(false);
  const searchRef = useRef<HTMLInputElement>(null);

  const info = useQuery({ queryKey: ["app-info"], queryFn: () => command<AppInfo>("app_info") });
  const session = useQuery({
    queryKey: ["session"],
    queryFn: () => command<SessionView>("current_session"),
    retry: false,
    // `session-locked` is the primary path; this poll is only a fallback for
    // an absolute expiry or a missed event.
    refetchInterval: 60_000,
  });

  useEffect(() => {
    if (!isDesktop) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<{ reason?: string; reauth_required?: boolean }>("session-locked", () => {
      if (disposed) return;
      // Drop cached payroll, people, and documents before showing the lock
      // screen; otherwise a frozen webview can still paint old data.
      queryClient.removeQueries({
        predicate: (query) =>
          query.queryKey[0] !== "session" && query.queryKey[0] !== "app-info",
      });
      void queryClient.invalidateQueries({ queryKey: ["session"] });
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [queryClient]);
  if (session.data) hadSession.current = true;
  const today = useQuery({
    queryKey: ["today"],
    queryFn: () => command<TodayView>("today"),
    enabled: Boolean(session.data) && !session.data?.locked,
    retry: false,
  });
  const deferredSearch = useDeferredValue(search);
  const results = useQuery({
    queryKey: ["search", deferredSearch],
    queryFn: () => command<SearchHit[]>("search", { query: deferredSearch }),
    enabled: deferredSearch.trim().length > 1 && Boolean(session.data),
  });
  const hits = results.data ?? [];

  useEffect(() => {
    function inEditable(target: EventTarget | null): boolean {
      const element = target as HTMLElement | null;
      if (!element) return false;
      const tag = element.tagName?.toLowerCase() ?? "";
      return tag === "input" || tag === "textarea" || tag === "select" || element.isContentEditable;
    }

    function onKey(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        searchRef.current?.focus();
        setSearchOpen(true);
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === "l") {
        event.preventDefault();
        if (session.data && !session.data.locked) {
          void command("lock").then(() => {
            void queryClient.invalidateQueries({ queryKey: ["session"] });
          });
        }
        return;
      }
      if (inEditable(event.target)) return;
      if (event.key === "/") {
        event.preventDefault();
        searchRef.current?.focus();
        setSearchOpen(true);
        return;
      }
      if (event.key === "?") {
        event.preventDefault();
        setShortcutsOpen(true);
        return;
      }
      if (event.key.toLowerCase() === "g") {
        gPrefix.current = Date.now();
        return;
      }
      if (gPrefix.current !== null && Date.now() - gPrefix.current < 1200) {
        gPrefix.current = null;
        const destination: Record<string, Surface> = {
          t: "today",
          h: "hire",
          p: "people",
          y: "pay",
          e: "attendance",
          r: "reports",
          a: "ask",
          s: "settings",
        };
        const next = destination[event.key.toLowerCase()];
        if (next) {
          event.preventDefault();
          setSurface(next);
          setSearchOpen(false);
          setSearch("");
        }
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [queryClient, session.data]);

  useEffect(() => {
    function unauthenticated(error: unknown): boolean {
      if (!error || typeof error !== "object") return false;
      const code = (error as { code?: unknown }).code;
      const message = (error as { message?: unknown }).message;
      return (
        code === "E_UNAUTHENTICATED" ||
        (typeof message === "string" && message.includes("E_UNAUTHENTICATED"))
      );
    }
    // The 12-hour absolute cap is the only automatic expiry left. When any
    // authenticated query reports it, drop the cached session so the UI
    // returns to login with an explanation instead of failing silently.
    if (
      session.data &&
      ((session.error && unauthenticated(session.error)) ||
        (today.error && unauthenticated(today.error)))
    ) {
      queryClient.setQueryData<SessionView | null>(["session"], null);
    }
  }, [queryClient, session.data, session.error, today.error]);

  if (info.isLoading) {
    return <div className="empty" style={{ minHeight: "100vh", display: "grid", placeItems: "center" }}>Opening HRAgents…</div>;
  }

  if (info.data?.recovery_required || showRecovery) {
    return (
      <Suspense fallback={<div className="empty" style={{ minHeight: "100vh", display: "grid", placeItems: "center" }}>Opening HRAgents…</div>}>
        <Recovery
          onRecovered={(recovered) => {
            setShowRecovery(false);
            queryClient.setQueryData(["session"], recovered);
            queryClient.setQueryData<AppInfo>(["app-info"], (current) =>
              current ? { ...current, recovery_required: false } : current,
            );
            void queryClient.invalidateQueries({ queryKey: ["today"] });
          }}
        />
      </Suspense>
    );
  }

  if (!session.data) {
    const expired =
      hadSession.current &&
      (session.error != null ||
        (today.error != null &&
          typeof today.error === "object" &&
          "code" in today.error &&
          (today.error as { code?: unknown }).code === "E_UNAUTHENTICATED"));
    return (
      <Login
        setupRequired={info.data?.setup_required ?? true}
        company={info.data?.company ?? null}
        onSignedIn={async () => {
          setShowRecovery(false);
          await Promise.all([
            queryClient.invalidateQueries({ queryKey: ["session"] }),
            queryClient.invalidateQueries({ queryKey: ["app-info"] }),
            queryClient.invalidateQueries({ queryKey: ["today"] }),
          ]);
        }}
        onRecover={() => setShowRecovery(true)}
        sessionNotice={
          expired
            ? "Your session ended (12-hour limit). Sign in again to continue."
            : null
        }
      />
    );
  }

  if (session.data.locked) {
    return (
      <LockScreen
        session={session.data}
        onUnlocked={() => queryClient.invalidateQueries({ queryKey: ["session"] })}
        onRecover={() => setShowRecovery(true)}
      />
    );
  }

  const approvals = today.data?.approvals.length ?? 0;

  function navigate(next: Surface) {
    setSurface(next);
    setFocus(null);
    setSearchOpen(false);
    setSearch("");
  }

  return (
    <div className="app">
      <a className="skip-link" href="#main-content">Skip to content</a>
      <aside className="rail">
        <div className="brand">
          <span className="brand-mark">HR</span>
          <div>
            <div className="brand-name">HRAgents</div>
            <div className="brand-sub">{info.data?.company ?? "HR cockpit"}</div>
          </div>
        </div>
        <nav className="rail-nav" aria-label="Primary">
          <div className="rail-label">Workspace</div>
          {NAV.map(({ id, labelKey, icon: Icon }) => {
            const label = t(labelKey);
            return (
              <button
                key={id}
                className={`nav-item ${surface === id ? "active" : ""}`}
                onClick={() => navigate(id)}
                onMouseEnter={() => PRELOAD[id]?.()}
                onFocus={() => PRELOAD[id]?.()}
                aria-current={surface === id ? "page" : undefined}
              >
                <Icon size={17} strokeWidth={1.9} />
                <span>{label}</span>
                {id === "today" && approvals > 0 ? <span className="count">{approvals}</span> : null}
              </button>
            );
          })}
        </nav>

        <div className="rail-footer">
          <div className="operator-chip">
            <Avatar name={session.data.display_name} />
            <div className="who" style={{ minWidth: 0 }}>
              <div style={{ fontWeight: 600, fontSize: 12.5 }}>{session.data.display_name}</div>
              <div style={{ fontSize: 11 }} className="muted">HR operator</div>
            </div>
          </div>
          <div className="row" style={{ gap: 4, padding: "4px 4px 0" }}>
            <button
              className="btn ghost sm"
              style={{ flex: 1 }}
              onClick={() => {
                void command("lock")
                  .catch(() => undefined)
                  .then(() => queryClient.invalidateQueries({ queryKey: ["session"] }));
              }}
            >
              <Lock size={13} /> <span>Lock</span>
            </button>
            <button
              className="btn ghost sm"
              style={{ flex: 1 }}
              onClick={async () => {
                // Sign-out must always land on login, even if the backend
                // already considers the session dead.
                try {
                  await command("logout");
                } catch {
                  // Ignore: clearing the cache below is what signs out the UI.
                } finally {
                  queryClient.setQueryData<SessionView | null>(["session"], null);
                  await queryClient.invalidateQueries();
                }
              }}
            >
              <LogOut size={13} /> <span>Sign out</span>
            </button>
          </div>
        </div>
      </aside>

      <main className="main" id="main-content" tabIndex={-1}>
        <header className="topbar">
          <div className="search">
            <Search size={15} className="search-icon" />
            <input
              ref={searchRef}
              value={search}
              onChange={(event) => {
                setSearch(event.target.value);
                setSearchOpen(true);
              }}
              onFocus={() => setSearchOpen(true)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  setSearchOpen(false);
                  setSearch("");
                  event.currentTarget.blur();
                }
              }}
              placeholder="Search people, candidates, documents…"
              aria-label="Global search"
            />
            <span className="kbd" style={{ position: "absolute", right: 8, top: 8 }}>Ctrl K</span>
            {searchOpen && search.trim().length > 1 ? (
              <div className="card" style={{ position: "absolute", top: 42, left: 0, right: 0, zIndex: 40, overflow: "hidden" }}>
                {hits.length === 0 ? (
                  <div className="card-pad small muted">{results.isLoading ? "Searching…" : "No matches"}</div>
                ) : (
                  <VirtualList
                    items={hits}
                    getKey={(hit) => `${hit.kind}-${hit.id}`}
                    ariaLabel="Search results"
                    height={Math.min(360, Math.max(56, hits.length * 56))}
                    estimateSize={56}
                    renderRow={(hit) => (
                      <button
                        className="list-row"
                        style={{ width: "100%", border: 0, background: "transparent", textAlign: "left", cursor: "pointer" }}
                        onClick={() => {
                          const surface: Surface = hit.kind === "candidate" || hit.kind === "job"
                            ? "hire"
                            : hit.kind === "policy"
                              ? "ask"
                              : hit.kind === "document"
                                ? hit.parent_kind === "candidate" ? "hire" : "people"
                                : "people";
                          const focusId = hit.kind === "document" ? hit.parent_id ?? hit.id : hit.id;
                          setFocus({ surface, id: focusId });
                          setSurface(surface);
                          setSearchOpen(false);
                          setSearch("");
                        }}
                      >
                        <span className="icon-box"><Search size={13} /></span>
                        <span className="grow">
                          <span className="title" style={{ display: "block" }}>{hit.title}</span>
                          <span className="meta" style={{ display: "block" }}>{hit.subtitle}</span>
                        </span>
                        <span className="pill">{hit.kind}</span>
                      </button>
                    )}
                  />
                )}
              </div>
            ) : null}
          </div>
          {!isDesktop ? <span className="preview-badge">Browser preview · demo data</span> : null}
          <div className="topbar-actions">
            <span className="pill ok"><ShieldCheck size={11} /> audited</span>
            <button className="btn ghost sm" onClick={() => setShortcutsOpen(true)} aria-label="Keyboard shortcuts">
              <span className="kbd">?</span> shortcuts
            </button>
            <span className="small faint">Ctrl+Shift+L to lock</span>
          </div>
        </header>

        <div className="content" onClick={() => setSearchOpen(false)}>
          <Suspense fallback={<div className="empty">Loading…</div>}>
            {surface === "today" ? <Today session={session.data} onNavigate={navigate} /> : null}
            {surface === "hire" ? <Hire session={session.data} focusId={focus?.surface === "hire" ? focus.id : undefined} /> : null}
            {surface === "people" ? <People focusId={focus?.surface === "people" ? focus.id : undefined} /> : null}
            {surface === "pay" ? <Pay session={session.data} /> : null}
            {surface === "attendance" ? <Attendance /> : null}
            {surface === "reports" ? <Reports /> : null}
            {surface === "ask" ? <Ask onNavigate={navigate} /> : null}
            {surface === "settings" ? <Settings session={session.data} /> : null}
          </Suspense>
        </div>
      </main>

      {shortcutsOpen ? (
        <Modal
          title="Keyboard shortcuts"
          subtitle="Press ? anywhere outside a text field to reopen this list."
          onClose={() => setShortcutsOpen(false)}
        >
          <div className="grid" style={{ gap: 14 }}>
            <ShortcutGroup title="Search">
              <Shortcut keys="Ctrl K" label="Focus search" />
              <Shortcut keys="/" label="Focus search" />
            </ShortcutGroup>
            <ShortcutGroup title="Navigate">
              <Shortcut keys="G then T" label="Go to Today" />
              <Shortcut keys="G then H" label="Go to Hire" />
              <Shortcut keys="G then P" label="Go to People" />
              <Shortcut keys="G then Y" label="Go to Pay" />
              <Shortcut keys="G then E" label="Go to Attendance" />
              <Shortcut keys="G then R" label="Go to Reports" />
              <Shortcut keys="G then A" label="Go to Ask" />
              <Shortcut keys="G then S" label="Go to Settings" />
            </ShortcutGroup>
            <ShortcutGroup title="Session">
              <Shortcut keys="Ctrl Shift L" label="Lock the app" />
              <Shortcut keys="Esc" label="Close a dialog" />
            </ShortcutGroup>
          </div>
        </Modal>
      ) : null}
    </div>
  );
}

function LockScreen({
  session,
  onUnlocked,
  onRecover,
}: {
  session: SessionView;
  onUnlocked: () => Promise<unknown>;
  onRecover: () => void;
}) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("unlock", { password });
      await onUnlocked();
    } catch (caught) {
      setError(typeof caught === "object" && caught && "message" in caught ? String((caught as { message: unknown }).message) : String(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div style={{ minHeight: "100vh", display: "grid", placeItems: "center", padding: 24 }}>
      <form className="card card-pad" style={{ width: "min(380px, 100%)" }} onSubmit={submit}>
        <div className="row" style={{ marginBottom: 14 }}>
          <span className="icon-box"><Lock size={16} /></span>
          <div>
            <div style={{ fontWeight: 650 }}>HRAgents is locked</div>
            <div className="small muted">{session.display_name} · HR operator</div>
          </div>
        </div>
        <Field label="Password">
          <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        <button className="btn primary" type="submit" disabled={busy || !password} style={{ width: "100%", marginTop: 12 }}>
          {busy ? "Unlocking…" : "Unlock"}
        </button>
        <div className="small faint" style={{ marginTop: 10 }}>
          Unlock needs the password. The database connection is closed while locked.
        </div>
        <button
          className="btn ghost sm"
          type="button"
          style={{ width: "100%", marginTop: 10 }}
          onClick={onRecover}
        >
          Use recovery key
        </button>
        <button
          className="btn ghost sm"
          type="button"
          style={{ width: "100%", marginTop: 6 }}
          onClick={() => {
            void command("logout").finally(() => {
              window.location.reload();
            });
          }}
        >
          Sign out
        </button>
      </form>
    </div>
  );
}

function Shortcut({ keys, label }: { keys: string; label: string }) {
  return (
    <div className="row" style={{ justifyContent: "space-between", gap: 10 }}>
      <span className="small">{label}</span>
      <span className="kbd">{keys}</span>
    </div>
  );
}

function ShortcutGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="grid" style={{ gap: 6 }}>
      <div className="small faint" style={{ textTransform: "uppercase", letterSpacing: "0.06em", fontSize: 10.5 }}>
        {title}
      </div>
      {children}
    </div>
  );
}
