import { useState } from "react";
import { AlertTriangle, KeyRound, ShieldCheck } from "lucide-react";
import { command } from "../api";
import type { AuditAnchorStatus } from "../types";
import { ErrorBox, Field, Modal, StatusPill, errorMessage } from "./ui";
import { useT } from "../i18n";

export function AnchorStatusCard({
  status,
  username,
  onChanged,
}: {
  status: AuditAnchorStatus | undefined;
  username?: string;
  onChanged?: () => void;
}) {
  const t = useT();
  const [repairOpen, setRepairOpen] = useState(false);
  const tone = status?.state === "ok" ? "ok" : status?.repairable ? "warn" : "bad";
  return (
    <>
      <div className="grid" style={{ gap: 8 }}>
        <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
          <span className="small">{t("settings_anchor")}</span>
          <StatusPill tone={tone} label={status?.state.replaceAll("_", " ") ?? t("settings_checking")} />
        </div>
        {status ? (
          <>
            <div className="small muted">{status.detail}</div>
            <div className="row small" style={{ gap: 8, flexWrap: "wrap" }}>
              <span>{t("anchor_file")}: <strong>{status.file.state}</strong></span>
              <span>{t("anchor_keychain")}: <strong>{status.keychain.state}</strong></span>
              <span>{t("anchor_sequence", { seq: status.anchor_seq ?? "—", live: status.live_seq })}</span>
            </div>
            {status.repairable && username ? (
              <button className="btn sm" type="button" onClick={() => setRepairOpen(true)}>
                <KeyRound size={13} /> {t("anchor_repair")}
              </button>
            ) : null}
          </>
        ) : null}
      </div>
      {repairOpen && status && username ? (
        <RepairAnchorModal
          username={username}
          status={status}
          onClose={() => setRepairOpen(false)}
          onRepaired={() => {
            setRepairOpen(false);
            onChanged?.();
          }}
        />
      ) : null}
    </>
  );
}

export function RepairAnchorModal({
  username,
  status,
  onClose,
  onRepaired,
}: {
  username: string;
  status: AuditAnchorStatus;
  onClose: () => void;
  onRepaired: (status: AuditAnchorStatus) => void;
}) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [reason, setReason] = useState("");
  const [confirmation, setConfirmation] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const reanchor = !status.repairable;

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const next = reanchor
        ? await command<AuditAnchorStatus>("reanchor_audit_chain", {
            username,
            password,
            reason,
            confirmation,
          })
        : await command<AuditAnchorStatus>("repair_audit_anchor", {
            username,
            password,
            reason,
          });
      onRepaired(next);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={reanchor ? t("anchor_reanchor_title") : t("anchor_repair_title")}
      subtitle={status.detail}
      onClose={onClose}
      footer={
        <>
          <button className="btn" type="button" onClick={onClose} disabled={busy}>{t("close")}</button>
          <button
            className="btn primary"
            type="submit"
            form="anchor-repair-form"
            disabled={busy || !password || reason.trim().length < (reanchor ? 10 : 5) || (reanchor && confirmation !== "REANCHOR")}
          >
            <ShieldCheck size={14} /> {busy ? t("common_saving") : reanchor ? t("anchor_reanchor") : t("anchor_repair")}
          </button>
        </>
      }
    >
      <form id="anchor-repair-form" className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <div className="notice">
          <AlertTriangle size={15} />
          <div>{reanchor ? t("anchor_reanchor_warning") : t("anchor_repair_warning")}</div>
        </div>
        <Field label={t("review_password")}>
          <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoFocus />
        </Field>
        <Field label={t("anchor_reason")}>
          <input value={reason} onChange={(event) => setReason(event.target.value)} />
        </Field>
        {reanchor ? (
          <Field label={t("anchor_confirmation")} hint={t("anchor_confirmation_hint")}>
            <input value={confirmation} onChange={(event) => setConfirmation(event.target.value)} autoComplete="off" />
          </Field>
        ) : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}
