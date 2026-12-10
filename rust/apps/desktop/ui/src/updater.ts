// Every green push to main publishes a signed patch release from the latest
// GitHub release; installed apps read that channel automatically.
import { useSyncExternalStore } from "react";
import { errorMessage } from "./components/ui";
import { isDesktop } from "./api";
import type { Translate } from "./i18n";

/**
 * One small store for update state. The Tauri updater resource is kept in a
 * module variable because it owns downloaded bytes on the Rust side; only the
 * serialisable summary is rendered.
 */

export type UpdatePhase =
  | "idle"
  | "unsupported"
  | "checking"
  | "current"
  | "available"
  | "downloading"
  | "ready"
  | "installing"
  | "error";

export interface UpdateState {
  phase: UpdatePhase;
  currentVersion: string | null;
  version: string | null;
  notes: string | null;
  publishedAt: string | null;
  downloadedBytes: number;
  totalBytes: number | null;
  error: string | null;
  lastChecked: string | null;
  autoInstall: boolean;
  manualCheck: boolean;
}

type PendingUpdate = {
  version: string;
  currentVersion?: string;
  body?: string;
  date?: string;
  download: (onEvent?: (event: unknown) => void) => Promise<void>;
  install: (options?: { restartAfterInstall?: boolean }) => Promise<void>;
  close: () => Promise<void>;
};

const AUTO_KEY = "hragents.updates.auto_install";
const SNOOZE_KEY = "hragents.updates.snooze";
const LAST_CHECK_KEY = "hragents.updates.last_check";
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;
const LAUNCH_THROTTLE_MS = 30 * 60 * 1000;
const SNOOZE_MS = 24 * 60 * 60 * 1000;

let pending: PendingUpdate | null = null;
let checking: Promise<void> | null = null;
let state: UpdateState = {
  phase: "idle",
  currentVersion: null,
  version: null,
  notes: null,
  publishedAt: null,
  downloadedBytes: 0,
  totalBytes: null,
  error: null,
  lastChecked: readStorage(LAST_CHECK_KEY),
  autoInstall: readAutoInstall(),
  manualCheck: false,
};

const listeners = new Set<() => void>();

function readStorage(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string | null): void {
  try {
    if (value === null) window.localStorage.removeItem(key);
    else window.localStorage.setItem(key, value);
  } catch {
    // Storage can be unavailable in hardened WebView profiles; the updater
    // still works, it just cannot remember a preference.
  }
}

function readAutoInstall(): boolean {
  const raw = readStorage(AUTO_KEY);
  return raw === null ? true : raw === "true";
}

function publish(patch: Partial<UpdateState>): void {
  state = { ...state, ...patch };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useUpdater(): UpdateState {
  return useSyncExternalStore(subscribe, () => state, () => state);
}

export function updateSnapshot(): UpdateState {
  return state;
}

export function setAutoInstall(value: boolean): void {
  writeStorage(AUTO_KEY, String(value));
  publish({ autoInstall: value });
}

export function isSnoozed(version: string | null): boolean {
  if (!version) return false;
  try {
    const raw = readStorage(SNOOZE_KEY);
    if (!raw) return false;
    const parsed = JSON.parse(raw) as { version?: string; until?: number };
    return parsed.version === version && typeof parsed.until === "number" && parsed.until > Date.now();
  } catch {
    return false;
  }
}

export function snoozeUpdate(version: string | null): void {
  if (!version) return;
  writeStorage(SNOOZE_KEY, JSON.stringify({ version, until: Date.now() + SNOOZE_MS }));
}

export function shouldCheckOnLaunch(): boolean {
  if (!isDesktop) return false;
  const last = readStorage(LAST_CHECK_KEY);
  if (!last) return true;
  const at = Date.parse(last);
  return Number.isNaN(at) || Date.now() - at >= LAUNCH_THROTTLE_MS;
}

export function nextCheckAt(): number {
  return Date.now() + CHECK_INTERVAL_MS;
}

export function updateInstalledInPreview(): boolean {
  return !isDesktop;
}

function progressEvent(event: unknown): { kind: "started" | "progress" | "finished"; total?: number; chunk?: number } | null {
  if (!event || typeof event !== "object") return null;
  const record = event as { event?: string; data?: { contentLength?: number; chunkLength?: number } };
  if (record.event === "Started") return { kind: "started", total: record.data?.contentLength };
  if (record.event === "Progress") return { kind: "progress", chunk: record.data?.chunkLength ?? 0 };
  if (record.event === "Finished") return { kind: "finished" };
  return null;
}

async function download(update: PendingUpdate): Promise<void> {
  pending = update;
  publish({
    phase: "downloading",
    version: update.version,
    currentVersion: update.currentVersion ?? null,
    notes: update.body ?? null,
    publishedAt: update.date ?? null,
    downloadedBytes: 0,
    totalBytes: null,
    error: null,
  });
  try {
    await update.download((event) => {
      const parsed = progressEvent(event);
      if (!parsed) return;
      if (parsed.kind === "started") {
        publish({ totalBytes: parsed.total ?? null, downloadedBytes: 0 });
      } else if (parsed.kind === "progress") {
        publish({ downloadedBytes: state.downloadedBytes + (parsed.chunk ?? 0) });
      }
    });
    publish({ phase: "ready", downloadedBytes: state.totalBytes ?? state.downloadedBytes });
  } catch (caught) {
    pending = null;
    publish({ phase: "error", error: errorMessage(caught) });
    try {
      await update.close();
    } catch {
      // The resource may already be gone after a failed download.
    }
  }
}

export async function checkForUpdate(options: { manual?: boolean; download?: boolean } = {}): Promise<void> {
  if (!isDesktop) {
    publish({ phase: "unsupported", manualCheck: options.manual ?? false });
    return;
  }
  if (checking) return checking;

  const manual = options.manual ?? false;
  const shouldDownload = options.download ?? true;
  checking = (async () => {
    publish({ phase: "checking", manualCheck: manual, error: null });
    try {
      const { check } = await import("@tauri-apps/plugin-updater");
      const update = (await check({ timeout: 30_000 })) as PendingUpdate | null;
      writeStorage(LAST_CHECK_KEY, new Date().toISOString());
      if (!update) {
        pending = null;
        publish({
          phase: "current",
          version: null,
          notes: null,
          publishedAt: null,
          downloadedBytes: 0,
          totalBytes: null,
          lastChecked: new Date().toISOString(),
        });
        return;
      }
      pending = update;
      publish({
        phase: "available",
        version: update.version,
        currentVersion: update.currentVersion ?? null,
        notes: update.body ?? null,
        publishedAt: update.date ?? null,
        downloadedBytes: 0,
        totalBytes: null,
        lastChecked: new Date().toISOString(),
      });
      if (shouldDownload) await download(update);
    } catch (caught) {
      const message = errorMessage(caught);
      // Before the first updater-enabled release exists, GitHub answers 404.
      // A launch check should say "up to date", not alarm the operator; a
      // manual check still reports the real failure.
      if (!manual && isMissingUpdateFeedError(message)) {
        publish({ phase: "current", error: null, lastChecked: new Date().toISOString() });
      } else {
        publish({ phase: "error", error: message });
      }
    } finally {
      checking = null;
    }
  })();
  return checking;
}

/**
 * Before the first updater-enabled release exists the feed answers 404.
 * Pin the shapes Tauri surfaces for that (its error text is not a stable
 * API, so this predicate is covered by unit tests and reviewed here):
 * non-manual checks treat these as "no feed yet", never as an alarm.
 */
export function isMissingUpdateFeedError(message: string): boolean {
  return /\b404\b|not found|could not fetch/i.test(message);
}

export async function installUpdate(): Promise<void> {
  if (!pending) {
    await checkForUpdate({ manual: true, download: true });
  }
  if (!pending) return;
  // Lock-or-abort, centralized: installing over an unlocked session can
  // cut a write mid-flight (the installer replaces files under SQLite).
  // Every entry point (toast, top bar, Settings, auto-install) funnels
  // through here, so the gate cannot be bypassed by a caller that forgot.
  if (isDesktop) {
    try {
      const { command } = await import("./api");
      // A probe that fails for anything other than "not authenticated"
      // (closed database) aborts the install via the outer catch —
      // never guess an unlocked database is closed.
      const session = await command<{ locked: boolean }>("current_session").catch((caught) => {
        if (
          caught &&
          typeof caught === "object" &&
          "code" in caught &&
          String((caught as { code: unknown }).code) === "E_UNAUTHENTICATED"
        ) {
          return null;
        }
        throw caught;
      });
      if (session && !session.locked) {
        await command("lock");
      }
    } catch (caught) {
      publish({ phase: "error", error: errorMessage(caught) });
      return;
    }
  }
  publish({ phase: "installing", error: null });
  try {
    // On Windows this exits the app and NSIS restarts it. On macOS/Linux the
    // install swaps the bundle and needs an explicit relaunch.
    await pending.install({ restartAfterInstall: true });
    if (!navigator.userAgent.includes("Windows")) {
      const { command } = await import("./api");
      await command("restart_app");
    }
  } catch (caught) {
    publish({ phase: "error", error: errorMessage(caught) });
  }
}

export function dismissUpdateError(): void {
  if (state.phase === "error") publish({ phase: "idle", error: null });
}

export function updateProgressPercent(): number | null {
  if (!state.totalBytes || state.totalBytes <= 0) return null;
  return Math.min(100, Math.round((state.downloadedBytes / state.totalBytes) * 100));
}

function versionLabel(version: string | null): string {
  return version ? `v${version.replace(/^v/, "")}` : "";
}

export function updatePhaseText(t: Translate, value: UpdateState): string {
  const next = versionLabel(value.version);
  switch (value.phase) {
    case "available":
      return t("updates_available", { version: next });
    case "downloading": {
      const percent = updateProgressPercent();
      return percent === null
        ? t("updates_downloading_unknown", { version: next })
        : t("updates_downloading", { version: next, percent });
    }
    case "ready":
      return t("updates_ready", { version: next });
    case "installing":
      return t("updates_installing", { version: next });
    case "checking":
      return t("updates_checking");
    case "current":
      return t("updates_current_latest");
    case "error":
      return t("updates_error", { message: value.error ?? "" });
    case "unsupported":
      return t("updates_unavailable");
    default:
      return t("updates_idle");
  }
}

export function updateCheckDue(): boolean {
  const last = state.lastChecked;
  if (!last) return true;
  const at = Date.parse(last);
  return Number.isNaN(at) || Date.now() - at >= CHECK_INTERVAL_MS;
}
