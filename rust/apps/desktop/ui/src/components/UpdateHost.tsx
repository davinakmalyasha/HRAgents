import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, RefreshCw, ShieldCheck } from "lucide-react";
import { command, isDesktop } from "../api";
import { errorMessage, useToast } from "./ui";
import { useT } from "../i18n";
import type { AppInfo, SessionView } from "../types";
import {
  checkForUpdate,
  installUpdate,
  isSnoozed,
  shouldCheckOnLaunch,
  snoozeUpdate,
  updateCheckDue,
  updatePhaseText,
  updateProgressPercent,
  useUpdater,
} from "../updater";

const AUTO_INSTALL_DELAY_MS = 8_000;

export function UpdateHost() {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const info = useQuery({ queryKey: ["app-info"], queryFn: () => command<AppInfo>("app_info") });
  const session = useQuery({
    queryKey: ["session"],
    queryFn: () => command<SessionView>("current_session"),
    retry: false,
  });
  const update = useUpdater();
  const [dismissed, setDismissed] = useState(false);
  const autoTried = useRef<string | null>(null);

  const setupRequired = info.data?.setup_required ?? true;
  // A login screen has no session and may report E_UNAUTHENTICATED. That is
  // the safest moment to install: the database is closed. Only wait while the
  // first session probe is still in flight.
  const sessionSettled = !session.isLoading;
  const unlocked = Boolean(session.data && !session.data.locked);
  const hasUpdate =
    update.phase === "available" ||
    update.phase === "downloading" ||
    update.phase === "ready" ||
    update.phase === "installing";

  useEffect(() => {
    if (!isDesktop || setupRequired) return;
    if (!shouldCheckOnLaunch()) return;
    void checkForUpdate({ download: true });
  }, [setupRequired]);

  useEffect(() => {
    if (!isDesktop || setupRequired) return;
    const timer = window.setInterval(() => {
      if (updateCheckDue()) void checkForUpdate({ download: true });
    }, 60 * 60 * 1000);
    return () => window.clearInterval(timer);
  }, [setupRequired]);

  useEffect(() => {
    if (!hasUpdate || dismissed) return;
    if (!isSnoozed(update.version)) return;
    setDismissed(true);
  }, [hasUpdate, dismissed, update.version]);

  useEffect(() => {
    if (update.phase !== "ready" || !update.autoInstall || unlocked || !sessionSettled) return;
    if (!update.version || isSnoozed(update.version)) return;
    if (autoTried.current === update.version) return;
    const timer = window.setTimeout(() => {
      autoTried.current = update.version;
      void installUpdate();
    }, AUTO_INSTALL_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [update.phase, update.version, update.autoInstall, unlocked, sessionSettled]);

  async function installNow() {
    setDismissed(false);
    if (unlocked) {
      // The installer terminates the process. Locking first closes SQLite and
      // clears the in-memory session so no HR work is cut off mid-write.
      try {
        await command("lock");
        queryClient.setQueryData<SessionView | null>(["session"], null);
      } catch (caught) {
        // Never install over an unlocked session: if locking failed the
        // database may be mid-write. Abort and tell the operator.
        toast.error(errorMessage(caught));
        return;
      }
    }
    await installUpdate();
  }

  function later() {
    snoozeUpdate(update.version);
    setDismissed(true);
  }

  if (!isDesktop || setupRequired || !hasUpdate || dismissed) return null;

  if (update.phase === "installing") {
    return (
      <div className="modal-backdrop" role="presentation">
        <div className="modal" role="alertdialog" aria-modal="true" aria-labelledby="update-installing-title">
          <div className="modal-head">
            <ShieldCheck size={18} />
            <h2 id="update-installing-title">{t("updates_installing_title")}</h2>
          </div>
          <div className="modal-body grid" style={{ gap: 12 }}>
            <div className="small muted">{updatePhaseText(t, update)}</div>
            <div className="update-progress" aria-hidden="true"><span style={{ width: "100%" }} /></div>
            <div className="small faint">{t("updates_install_note")}</div>
          </div>
        </div>
      </div>
    );
  }

  const percent = updateProgressPercent();
  const canInstall = update.phase === "ready";
  return (
    <div className="update-toast card" role="status" aria-live="polite">
      <div className="row" style={{ gap: 10, alignItems: "flex-start" }}>
        <span className="icon-box"><Download size={15} /></span>
        <div className="grow" style={{ minWidth: 0 }}>
          <div style={{ fontWeight: 620, fontSize: 13 }}>{t("updates_title")}</div>
          <div className="small muted" style={{ marginTop: 3 }}>{updatePhaseText(t, update)}</div>
          {update.phase === "downloading" ? (
            <div className="update-progress" aria-hidden="true" style={{ marginTop: 8 }}>
              <span style={{ width: percent === null ? "35%" : `${percent}%` }} />
            </div>
          ) : null}
          {update.phase === "ready" && update.notes ? (
            <details style={{ marginTop: 8 }}>
              <summary className="small">{t("updates_release_notes")}</summary>
              <div className="small muted" style={{ whiteSpace: "pre-wrap", marginTop: 6 }}>
                {update.notes}
              </div>
            </details>
          ) : null}
          {update.phase === "available" ? (
            <div className="small faint" style={{ marginTop: 6 }}>{t("updates_secure")}</div>
          ) : null}
        </div>
      </div>
      <div className="row" style={{ gap: 8, justifyContent: "flex-end", marginTop: 10 }}>
        <button className="btn ghost sm" type="button" onClick={later}>{t("updates_later")}</button>
        {canInstall ? (
          <button className="btn primary sm" type="button" onClick={() => void installNow()}>
            <RefreshCw size={13} /> {t("updates_install")}
          </button>
        ) : null}
      </div>
    </div>
  );
}
