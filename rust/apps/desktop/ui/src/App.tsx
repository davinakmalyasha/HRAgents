import { Suspense, lazy, useDeferredValue, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import {
  BarChart3,
  Bell,
  Briefcase,
  CalendarDays,
  Copy,
  Download,
  FolderOpen,
  Lock,
  LogOut,
  MessageSquare,
  MessageSquareWarning,
  Minus,
  Monitor,
  Moon,
  RefreshCw,
  Search,
  Settings as SettingsIcon,
  Square,
  Sun,
  Users,
  Wallet,
  X,
} from "lucide-react";
import { command, isDesktop, formatDate } from "./api";
import { notifySessionUnlocked, useT, useTheme } from "./i18n";
import { reminderDetail, reminderTitle } from "./localized-text";
import type { StringKey } from "./i18n";
import type { AppInfo, Notification, SearchHit, SearchView, SessionView, TodayView } from "./types";
import type { Surface } from "./nav";
import { Login } from "./screens/Login";
import { AskBubble } from "./components/AskBubble";
import {
  checkForUpdate,
  installUpdate,
  updatePhaseText,
  updateProgressPercent,
  useUpdater,
} from "./updater";

// Today is the landing surface but it is only needed after login, so it loads
// on demand like the other surfaces. Login stays in the main bundle because a
// logged-out first paint needs it immediately.
const Today = lazy(() => import("./screens/Today").then((module) => ({ default: module.Today })));
const Recovery = lazy(() =>
  import("./screens/Recovery").then((module) => ({ default: module.Recovery })),
);
import { Avatar, ErrorBoundary, ErrorBox, Field, Modal, anyModalOpen, errorMessage, PasswordField, useToast } from "./components/ui";
import { resetAgentStore } from "./components/useAgent";
import { VirtualList } from "./components/VirtualList";

// Landing screens stay in the main bundle; the rest load on first visit.
const Hire = lazy(() => import("./screens/Hire").then((module) => ({ default: module.Hire })));
const People = lazy(() => import("./screens/People").then((module) => ({ default: module.People })));
const Pay = lazy(() => import("./screens/Pay").then((module) => ({ default: module.Pay })));
const Attendance = lazy(() => import("./screens/Attendance").then((module) => ({ default: module.Attendance })));
const Complaints = lazy(() => import("./screens/Complaints").then((module) => ({ default: module.Complaints })));
const Reports = lazy(() => import("./screens/Reports").then((module) => ({ default: module.Reports })));
const DocumentsVault = lazy(() => import("./screens/DocumentsVault").then((module) => ({ default: module.DocumentsVault })));
const Ask = lazy(() => import("./screens/Ask").then((module) => ({ default: module.Ask })));
const Settings = lazy(() => import("./screens/Settings").then((module) => ({ default: module.Settings })));

type AppSurface = Surface | "complaints";

const PRELOAD: Partial<Record<AppSurface, () => void>> = {
  today: () => void import("./screens/Today"),
  hire: () => void import("./screens/Hire"),
  people: () => void import("./screens/People"),
  pay: () => void import("./screens/Pay"),
  attendance: () => void import("./screens/Attendance"),
  complaints: () => void import("./screens/Complaints"),
  reports: () => void import("./screens/Reports"),
  documents: () => void import("./screens/DocumentsVault"),
  ask: () => void import("./screens/Ask"),
  settings: () => void import("./screens/Settings"),
};

const NAV: { id: AppSurface; labelKey: StringKey; icon: typeof Sun }[] = [
  { id: "today", labelKey: "nav_today", icon: Sun },
  { id: "hire", labelKey: "nav_hire", icon: Briefcase },
  { id: "people", labelKey: "nav_people", icon: Users },
  { id: "pay", labelKey: "nav_pay", icon: Wallet },
  { id: "attendance", labelKey: "nav_attendance", icon: CalendarDays },
  { id: "complaints", labelKey: "nav_complaints", icon: MessageSquareWarning },
  { id: "reports", labelKey: "nav_reports", icon: BarChart3 },
  { id: "documents", labelKey: "nav_documents", icon: FolderOpen },
  { id: "ask", labelKey: "nav_ask", icon: MessageSquare },
  { id: "settings", labelKey: "nav_settings", icon: SettingsIcon },
];

export function App() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const t = useT();  const [surface, setSurface] = useState<AppSurface>("today");
  const [showRecovery, setShowRecovery] = useState(false);
  const [focus, setFocus] = useState<{ surface: AppSurface; id: string } | null>(null);
  const [search, setSearch] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchActive, setSearchActive] = useState(0);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [notificationsOpen, setNotificationsOpen] = useState(false);
  const [notificationsBusy, setNotificationsBusy] = useState(false);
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
      resetAgentStore();
      queryClient.removeQueries({
        predicate: (query) =>
          query.queryKey[0] !== "session" && query.queryKey[0] !== "app-info",
      });
      void queryClient.invalidateQueries({ queryKey: ["session"] });
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    }).catch(() => undefined);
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
  const notifications = useQuery({
    queryKey: ["notifications"],
    queryFn: () => command<Notification[]>("notifications", { include_dismissed: false }),
    enabled: Boolean(session.data) && !session.data?.locked,
    refetchInterval: 60_000,
  });
  const unread = (notifications.data ?? []).filter((item) => !item.read_at).length;
  const deferredSearch = useDeferredValue(search);
  const results = useQuery({
    queryKey: ["search", deferredSearch],
    queryFn: () => command<SearchView>("search", { query: deferredSearch }),
    enabled: deferredSearch.trim().length > 1 && Boolean(session.data),
  });
  const hits = results.data?.hits ?? [];
  const searchTruncated = results.data?.truncated ?? false;

  function openSearchHit(hit: SearchHit) {
    const surface: AppSurface = hit.kind === "candidate" || hit.kind === "job"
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
    setSearchActive(0);
  }

  /** Notifications carry a subject; send the operator to the owning surface. */
  function subjectSurface(subjectType: string): Surface {
    switch (subjectType) {
      case "payroll_run":
        return "pay";
      case "application":
      case "candidate":
      case "job":
      case "offer":
      case "schedule_proposal":
      case "message":
        return "hire";
      case "document":
        return "documents";
      case "erasure_request":
      case "breach":
        return "settings";
      default:
        return "people";
    }
  }

  useEffect(() => {
    setSearchActive(0);
    setSearchOpen(true);
  }, [search]);

  useEffect(() => {
    function inEditable(target: EventTarget | null): boolean {
      const element = target as HTMLElement | null;
      if (!element) return false;
      const tag = element.tagName?.toLowerCase() ?? "";
      return tag === "input" || tag === "textarea" || tag === "select" || element.isContentEditable;
    }

    function onKey(event: KeyboardEvent) {
      // Global shortcuts are inert while a dialog is open: the modal owns
      // the keyboard (Escape/Tab) until it closes.
      if (anyModalOpen()) return;
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        searchRef.current?.focus();
        setSearchOpen(true);
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === "l") {
        event.preventDefault();
        if (session.data && !session.data.locked) {
          void command("lock")
            .then(() => {
              void queryClient.invalidateQueries({ queryKey: ["session"] });
            })
            .catch((caught) => toast.error(errorMessage(caught)));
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
      if (gPrefix.current !== null && Date.now() - gPrefix.current >= 1200) {
        gPrefix.current = null;
      }
      if (gPrefix.current !== null && Date.now() - gPrefix.current < 1200) {
        gPrefix.current = null;
        const destination: Record<string, AppSurface> = {
          t: "today",
          h: "hire",
          p: "people",
          y: "pay",
          e: "attendance",
          r: "reports",
          d: "documents",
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
      // Absolute expiry: the Ask thread belongs to the dead session too.
      resetAgentStore();
      queryClient.setQueryData<SessionView | null>(["session"], null);
    }
  }, [queryClient, session.data, session.error, today.error]);

  if (info.isLoading) {
    return <div className="empty" style={{ minHeight: "100vh", display: "grid", placeItems: "center" }}>{t("app_opening")}</div>;
  }

  if (info.data?.recovery_required || info.data?.restore_interrupted || showRecovery) {
    return (
      <ErrorBoundary title={t("app_render_error")} retryLabel={t("retry")}>
      <Suspense fallback={<div className="empty" style={{ minHeight: "100vh", display: "grid", placeItems: "center" }}>{t("app_opening")}</div>}>
        <Recovery
          interruptedSnapshot={info.data?.restore_interrupted ?? null}
          onRecovered={(recovered) => {
            resetAgentStore();
            notifySessionUnlocked();
            setShowRecovery(false);
            queryClient.setQueryData(["session"], recovered);
            queryClient.setQueryData<AppInfo>(["app-info"], (current) =>
              current ? { ...current, recovery_required: false, restore_interrupted: null } : current,
            );
            void queryClient.invalidateQueries({ queryKey: ["today"] });
          }}
        />
      </Suspense>
      </ErrorBoundary>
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
          notifySessionUnlocked();
          setShowRecovery(false);
          await Promise.all([
            queryClient.invalidateQueries({ queryKey: ["session"] }),
            queryClient.invalidateQueries({ queryKey: ["app-info"] }),
            queryClient.invalidateQueries({ queryKey: ["today"] }),
          ]);
        }}
        onRecover={() => setShowRecovery(true)}
        sessionNotice={expired ? t("app_session_expired") : null}
      />
    );
  }

  if (session.data.locked) {
    return (
      <LockScreen
        session={session.data}
        onUnlocked={() => {
          notifySessionUnlocked();
          return queryClient.invalidateQueries({ queryKey: ["session"] });
        }}
        onRecover={() => setShowRecovery(true)}
      />
    );
  }

  const approvals = today.data?.approvals.length ?? 0;

  function navigate(next: AppSurface, id?: string) {
    setSurface(next);
    setFocus(id ? { surface: next, id } : null);
    setSearchOpen(false);
    setSearch("");
  }

  return (
    <div className="app">
      <a className="skip-link" href="#main-content">{t("app_skip_content")}</a>
      <aside className="rail">
        <div className="brand">
          <span className="brand-mark">HR</span>
          <div>
            <div className="brand-name">HRAgents</div>
            <div className="brand-sub">{info.data?.company ?? t("app_hr_cockpit")}</div>
          </div>
        </div>
        <nav className="rail-nav" aria-label={t("app_nav_primary")}>
          <div className="rail-label">{t("app_workspace")}</div>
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
                title={label}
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
              <div style={{ fontSize: 11 }} className="muted">{t("app_hr_operator")}</div>
            </div>
          </div>
          <div className="row" style={{ gap: 4, padding: "4px 4px 0" }}>
            <UpdateButton compact />
            <button
              className="btn ghost sm"
              style={{ flex: 1 }}
              title={t("lock")}
              onClick={() => {
                void command("lock")
                  .catch((caught) => toast.error(errorMessage(caught)))
                  .then(() => queryClient.invalidateQueries({ queryKey: ["session"] }));
              }}
            >
              <Lock size={13} /> <span>{t("lock")}</span>
            </button>
            <button
              className="btn ghost sm"
              style={{ flex: 1 }}
              title={t("sign_out")}
              onClick={async () => {
                // Sign-out must always land on login, even if the backend
                // already considers the session dead.
                try {
                  await command("logout");
                } catch {
                  // Ignore: clearing the cache below is what signs out the UI.
                } finally {
                  resetAgentStore();
                  queryClient.setQueryData<SessionView | null>(["session"], null);
                  await queryClient.invalidateQueries();
                }
              }}
            >
              <LogOut size={13} /> <span>{t("sign_out")}</span>
            </button>
          </div>
        </div>
      </aside>

      <main className="main" id="main-content" tabIndex={-1}>
        <header className={isDesktop ? "topbar topbar-desktop" : "topbar"} data-tauri-drag-region={isDesktop || undefined}>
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
                  return;
                }
                if (hits.length === 0) return;
                if (event.key === "ArrowDown") {
                  event.preventDefault();
                  setSearchActive((index) => Math.min(index + 1, hits.length - 1));
                } else if (event.key === "ArrowUp") {
                  event.preventDefault();
                  setSearchActive((index) => Math.max(index - 1, 0));
                } else if (event.key === "Enter") {
                  const hit = hits[Math.min(searchActive, hits.length - 1)];
                  if (!hit) return;
                  event.preventDefault();
                  openSearchHit(hit);
                }
              }}
              role="combobox"
              aria-expanded={searchOpen && search.trim().length > 1}
              aria-controls="global-search-results"
              aria-autocomplete="list"
              aria-activedescendant={hits[searchActive] ? `search-hit-${hits[searchActive].kind}-${hits[searchActive].id}` : undefined}
              placeholder={t("app_search_placeholder")}
              aria-label={t("app_search_aria")}
            />
            <span className="kbd" style={{ position: "absolute", right: 8, top: 8 }}>Ctrl K</span>
            {searchOpen && search.trim().length > 1 ? (
              <div id="global-search-results" role="listbox" className="card" style={{ position: "absolute", top: 42, left: 0, right: 0, zIndex: 40, overflow: "hidden" }}>
                {hits.length === 0 ? (
                  <div className="card-pad small muted">{results.isLoading ? t("app_searching") : t("common_no_results")}</div>
                ) : (
                  <>
                  <VirtualList
                    items={hits}
                    getKey={(hit) => `${hit.kind}-${hit.id}`}
                    ariaLabel={t("app_search_results")}
                    height={Math.min(360, Math.max(56, hits.length * 56))}
                    estimateSize={56}
                    renderRow={(hit) => (
                      <button
                        id={`search-hit-${hit.kind}-${hit.id}`}
                        role="option"
                        aria-selected={hits[searchActive]?.id === hit.id && hits[searchActive]?.kind === hit.kind}
                        className="list-row"
                        style={{
                          width: "100%",
                          border: 0,
                          background: hits[searchActive]?.id === hit.id && hits[searchActive]?.kind === hit.kind ? "var(--surface-muted)" : "transparent",
                          textAlign: "left",
                          cursor: "pointer",
                        }}
                        onMouseEnter={() => {
                          const index = hits.findIndex((entry) => entry.id === hit.id && entry.kind === hit.kind);
                          if (index >= 0) setSearchActive(index);
                        }}
                        onClick={() => openSearchHit(hit)}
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
                  {searchTruncated ? (
                    <div className="card-pad small muted">{t("app_search_truncated")}</div>
                  ) : null}
                  </>
                )}
              </div>
            ) : null}
          </div>
          {!isDesktop ? <span className="preview-badge">{t("preview_badge")}</span> : null}
          <div className="topbar-actions">
            <ThemeButton />
            <button
              className="btn ghost sm"
              onClick={() => setNotificationsOpen(true)}
              aria-label={unread > 0 ? t("app_notifications_unread", { count: unread }) : t("app_notifications")}
              style={{ position: "relative" }}
            >
              <Bell size={15} />
              {unread > 0 ? <span className="count" style={{ position: "absolute", top: -6, right: -6 }}>{unread}</span> : null}
            </button>
            <button className="btn ghost sm" onClick={() => setShortcutsOpen(true)} aria-label={t("app_keyboard_shortcuts")}>
              <span className="kbd">?</span> {t("app_shortcuts")}
            </button>
            <WindowControls />
          </div>
        </header>

        <div className="content" onClick={() => setSearchOpen(false)}>
          <ErrorBoundary key={surface} title={t("app_render_error")} retryLabel={t("retry")}>
          <Suspense fallback={<div className="empty">{t("loading")}</div>}>
            {surface === "today" ? <Today session={session.data} onNavigate={navigate} /> : null}
            {surface === "hire" ? <Hire session={session.data} focusId={focus?.surface === "hire" ? focus.id : undefined} /> : null}
            {surface === "people" ? <People session={session.data} focusId={focus?.surface === "people" ? focus.id : undefined} /> : null}
            {surface === "pay" ? <Pay session={session.data} focusId={focus?.surface === "pay" ? focus.id : undefined} /> : null}
            {surface === "attendance" ? <Attendance session={session.data} /> : null}
            {surface === "complaints" ? <Complaints session={session.data} /> : null}
            {surface === "reports" ? <Reports onNavigate={navigate} /> : null}
            {surface === "documents" ? <DocumentsVault onNavigate={navigate} /> : null}
            {surface === "ask" ? <Ask onNavigate={navigate} session={session.data} /> : null}
            {surface === "settings" ? <Settings session={session.data} focusId={focus?.surface === "settings" ? focus.id : undefined} /> : null}
          </Suspense>
          </ErrorBoundary>
        </div>
      </main>

      {notificationsOpen ? (
        <Modal
          title={t("app_notifications")}
          subtitle={t("app_notifications_subtitle")}
          onClose={() => setNotificationsOpen(false)}
        >
          {(notifications.data ?? []).length === 0 ? (
            <div className="empty">{t("app_nothing_attention")}</div>
          ) : (
            <div className="grid" style={{ gap: 8 }}>
              {unread > 0 ? (
                <div className="row" style={{ justifyContent: "flex-end" }}>
                  <button
                    className="btn sm"
                    disabled={notificationsBusy}
                    onClick={async () => {
                      if (notificationsBusy) return;
                      setNotificationsBusy(true);
                      try {
                        for (const item of notifications.data ?? []) {
                          if (!item.read_at) await command("mark_notification_read", { id: item.id });
                        }
                      } catch (caught) {
                        toast.error(errorMessage(caught));
                      } finally {
                        // Refetch even on partial failure so read state
                        // shown is the server truth, not a stale blend.
                        setNotificationsBusy(false);
                        await notifications.refetch();
                        await queryClient.invalidateQueries({ queryKey: ["unread-notifications"] });
                      }
                    }}
                  >
                    {t("app_mark_all_read")}
                  </button>
                </div>
              ) : null}
              {(notifications.data ?? []).map((item) => (
                <div
                  className="list-row"
                  key={item.id}
                  style={{ opacity: item.read_at ? 0.62 : 1, alignItems: "flex-start" }}
                >
                  <span className={`icon-box ${item.severity === "urgent" ? "urgent" : item.severity === "warning" ? "warn" : ""}`}>
                    <Bell size={14} />
                  </span>
                  <div className="grow">
                    <div className="title">{reminderTitle(item, t)}</div>
                    <div className="meta">{reminderDetail(item, t)}</div>
                    <div className="small faint" style={{ marginTop: 2 }}>
                      {item.due_on ? t("app_due", { date: formatDate(item.due_on) }) : item.kind.replaceAll("_", " ")}
                    </div>
                  </div>
                  <div className="row" style={{ gap: 4 }}>
                    {item.subject_id ? (
                      <button
                        className="btn sm"
                        onClick={async () => {
                          try {
                            if (!item.read_at) {
                              await command("mark_notification_read", { id: item.id });
                              await notifications.refetch();
                            }
                          } finally {
                            setNotificationsOpen(false);
                            navigate(subjectSurface(item.subject_type), item.subject_id ?? undefined);
                          }
                        }}
                      >
                        {t("common_open")}
                      </button>
                    ) : null}
                    {!item.read_at ? (
                      <button
                        className="btn ghost sm"
                        onClick={async () => {
                          try {
                            await command("mark_notification_read", { id: item.id });
                            await notifications.refetch();
                            await queryClient.invalidateQueries({ queryKey: ["unread-notifications"] });
                          } catch (caught) {
                            toast.error(errorMessage(caught));
                          }
                        }}
                      >
                        {t("common_read")}
                      </button>
                    ) : null}
                    <button
                      className="btn ghost sm"
                      onClick={async () => {
                        try {
                          await command("dismiss_notification", { id: item.id });
                          await notifications.refetch();
                          await queryClient.invalidateQueries({ queryKey: ["unread-notifications"] });
                        } catch (caught) {
                          toast.error(errorMessage(caught));
                        }
                      }}
                      aria-label={t("app_dismiss_item", { title: reminderTitle(item, t) })}
                    >
                      {t("common_dismiss")}
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Modal>
      ) : null}

      {shortcutsOpen ? (
        <Modal
          title={t("app_keyboard_shortcuts")}
          subtitle={t("app_shortcuts_subtitle")}
          onClose={() => setShortcutsOpen(false)}
        >
          <div className="grid" style={{ gap: 14 }}>
            <ShortcutGroup title={t("app_group_search")}>
              <Shortcut keys="Ctrl K" label={t("app_focus_search")} />
              <Shortcut keys="/" label={t("app_focus_search")} />
            </ShortcutGroup>
            <ShortcutGroup title={t("app_group_navigate")}>
              <Shortcut keys="G then T" label={t("app_go_today")} />
              <Shortcut keys="G then H" label={t("app_go_hire")} />
              <Shortcut keys="G then P" label={t("app_go_people")} />
              <Shortcut keys="G then Y" label={t("app_go_pay")} />
              <Shortcut keys="G then E" label={t("app_go_attendance")} />
              <Shortcut keys="G then R" label={t("app_go_reports")} />
              <Shortcut keys="G then A" label={t("app_go_ask")} />
              <Shortcut keys="G then S" label={t("app_go_settings")} />
            </ShortcutGroup>
            <ShortcutGroup title={t("app_group_session")}>
              <Shortcut keys="Ctrl Shift L" label={t("app_lock_app")} />
              <Shortcut keys="Esc" label={t("app_close_dialog")} />
            </ShortcutGroup>
          </div>
        </Modal>
      ) : null}
      {session.data ? <AskBubble session={session.data} /> : null}
    </div>
  );
}

/** Update affordance beside the operator profile. A badge means a signed
 *  release is downloaded and ready; the tooltip and label carry the exact
 *  state. */
function UpdateButton({ compact = false }: { compact?: boolean }) {
  const t = useT();
  const update = useUpdater();
  const [busy, setBusy] = useState(false);
  if (!isDesktop) return null;

  const ready = update.phase === "ready";
  const available = update.phase === "available" || update.phase === "downloading";
  const label = updatePhaseText(t, update);
  const percent = updateProgressPercent();

  async function activate() {
    if (busy) return;
    setBusy(true);
    try {
      if (ready) {
        // installUpdate locks-or-aborts centrally before installing.
        await installUpdate();
      } else {
        await checkForUpdate({ manual: true, download: true });
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <button
      className="btn ghost sm"
      type="button"
      onClick={() => void activate()}
      title={label}
      style={compact ? { flex: 1, position: "relative" } : { position: "relative" }}
    >
      {ready ? <Download size={15} /> : <RefreshCw size={15} className={update.phase === "checking" || busy ? "spin" : undefined} />}
      {/* Name comes from content so the visible badge and percentage are
          always part of it; the badge itself is decorative. */}
      <span className="sr-only">{label}{available && percent !== null ? ` ${percent}%` : ""}</span>
      {ready ? <span className="count" aria-hidden="true" style={{ position: "absolute", top: -6, right: -6 }}>1</span> : null}
      {!compact && available && percent !== null ? (
        <span className="small faint" aria-hidden="true" style={{ marginLeft: 2 }}>{percent}%</span>
      ) : null}
      {!compact && update.phase === "checking" ? <span className="small faint" aria-hidden="true" style={{ marginLeft: 2 }}>…</span> : null}
    </button>
  );
}

/** One-click theme control. Cycles light → dark → system (follows the
 *  device). The full choice, including language, lives at the top of
 *  Settings. */
function ThemeButton() {
  const t = useT();
  const { theme, resolved, setTheme } = useTheme();
  const next = theme === "light" ? ("dark" as const) : theme === "dark" ? ("system" as const) : ("light" as const);
  const Icon = theme === "light" ? Sun : theme === "dark" ? Moon : Monitor;
  const modeLabel =
    theme === "system"
      ? t("settings_theme_system", { mode: resolved })
      : theme === "light"
        ? t("settings_theme_light")
        : t("settings_theme_dark");
  return (
    <button
      className="btn ghost sm"
      type="button"
      onClick={() => setTheme(next)}
      title={t("app_theme_title")}
      style={{ position: "relative" }}
    >
      <Icon size={15} />
      <span className="sr-only">{t("app_theme_label", { mode: modeLabel })}</span>
    </button>
  );
}

/** Native window controls for the frameless window. Rendered only on desktop;
 *  the browser preview keeps the browser chrome. */
function WindowControls() {
  const t = useT();
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    if (!isDesktop) return;
    let stop: (() => void) | undefined;
    let cancelled = false;
    void (async () => {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const win = getCurrentWindow();
        setMaximized(await win.isMaximized());
        stop = await win.onResized(async () => {
          if (!cancelled) setMaximized(await win.isMaximized());
        });
      } catch {
        // Preview or an older shell: stay with plain buttons.
      }
    })();
    return () => {
      cancelled = true;
      stop?.();
    };
  }, []);
  if (!isDesktop) return null;
  async function act(kind: "minimize" | "toggle" | "close") {
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const win = getCurrentWindow();
      if (kind === "minimize") await win.minimize();
      else if (kind === "toggle") {
        await win.toggleMaximize();
        setMaximized(await win.isMaximized());
      } else await win.close();
    } catch {
      // Ignore: the OS chrome is the fallback; it is gone only when the
      // frameless window actually applied these permissions.
    }
  }
  return (
    <div className="window-controls" role="group" aria-label={t("app_window_controls")}>
      <button className="win-btn" type="button" onClick={() => void act("minimize")} aria-label={t("app_window_minimize")} title={t("app_window_minimize")}>
        <Minus size={15} />
      </button>
      <button className="win-btn" type="button" onClick={() => void act("toggle")} aria-label={maximized ? t("app_window_restore") : t("app_window_maximize")} title={maximized ? t("app_window_restore") : t("app_window_maximize")}>
        {maximized ? <Copy size={14} /> : <Square size={14} />}
      </button>
      <button className="win-btn win-close" type="button" onClick={() => void act("close")} aria-label={t("app_window_close")} title={t("app_window_close")}>
        <X size={15} />
      </button>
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
  const t = useT();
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
      setError(errorMessage(caught));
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
            <div style={{ fontWeight: 650 }}>{t("app_locked_title")}</div>
            <div className="small muted">{session.display_name} · {t("app_hr_operator")}</div>
          </div>
        </div>
        <Field label={t("common_password")}>
          <PasswordField value={password} onChange={setPassword} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        <button className="btn primary" type="submit" disabled={busy || !password} style={{ width: "100%", marginTop: 12 }}>
          {busy ? t("app_unlocking") : t("app_unlock")}
        </button>
        <div className="small faint" style={{ marginTop: 10 }}>
          {t("app_unlock_hint")}
        </div>
        <button
          className="btn ghost sm"
          type="button"
          style={{ width: "100%", marginTop: 10 }}
          onClick={onRecover}
        >
          {t("app_use_recovery_key")}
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
          {t("sign_out")}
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
