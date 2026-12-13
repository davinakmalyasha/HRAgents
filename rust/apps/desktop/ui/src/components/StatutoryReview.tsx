import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, FileCheck2, ShieldCheck } from "lucide-react";
import { businessToday, command, isDesktop } from "../api";
import type {
  RecordStatutoryReviewInput,
  ReviewScope,
  ReviewSubjectKind,
  StatutoryPacketExport,
  StatutoryReview,
  StatutoryReviewStatus,
} from "../types";
import { ErrorBox, Field, Modal, StatusPill, errorMessage, PasswordField } from "./ui";
import { useT } from "../i18n";

export interface ReviewSubject {
  kind: ReviewSubjectKind;
  id: string;
  scope: ReviewScope;
  label: string;
  contentHash?: string;
}

export function ReviewIssues({
  issues,
  onRecord,
}: {
  issues: StatutoryReviewStatus[];
  onRecord?: (issue: StatutoryReviewStatus) => void;
}) {
  const t = useT();
  if (issues.length === 0) {
    return (
      <div className="notice">
        <CheckCircle2 size={15} />
        <div>{t("review_ready")}</div>
      </div>
    );
  }
  return (
    <div className="grid" style={{ gap: 8 }}>
      <div className="row" style={{ gap: 7, fontWeight: 620 }}>
        <AlertTriangle size={15} />
        {t("review_blocked", { count: issues.length })}
      </div>
      {issues.map((issue) => (
        <div className="card card-pad small" key={`${issue.subject_kind}-${issue.subject_id}`}>
          <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
            <span>{issue.label}</span>
            <StatusPill
              tone={issue.verified === false ? "bad" : "warn"}
              label={issue.verified === false ? t("settings_unverified") : t("review_pending")}
            />
          </div>
          {issue.detail ? <div className="muted" style={{ marginTop: 4 }}>{issue.detail}</div> : null}
          {issue.content_hash ? (
            <div className="mono faint" style={{ marginTop: 4 }}>
              {t("review_hash", { hash: issue.content_hash.slice(0, 16) })}
            </div>
          ) : null}
          {onRecord && issue.content_hash ? (
            <button className="btn sm" type="button" style={{ marginTop: 6 }} onClick={() => onRecord(issue)}>
              <ShieldCheck size={13} /> {t("review_record")}
            </button>
          ) : null}
        </div>
      ))}
    </div>
  );
}

export function RecordReviewModal({
  subject,
  onClose,
  onRecorded,
}: {
  subject: ReviewSubject;
  onClose: () => void;
  onRecorded?: (review: StatutoryReview) => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [reviewerName, setReviewerName] = useState("");
  const [reviewerFirm, setReviewerFirm] = useState("");
  const [reference, setReference] = useState("");
  const [reviewedOn, setReviewedOn] = useState(businessToday());
  const [note, setNote] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      const input: RecordStatutoryReviewInput = {
        subject_kind: subject.kind,
        subject_id: subject.id,
        scope: subject.scope,
        reviewer_name: reviewerName,
        reviewer_firm: reviewerFirm || null,
        reviewer_reference: reference,
        reviewed_on: reviewedOn,
        note: note || null,
      };
      const review = await command<StatutoryReview>("record_statutory_review", { input });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["statutory-reviews"] }),
        queryClient.invalidateQueries({ queryKey: ["rate-tables"] }),
        queryClient.invalidateQueries({ queryKey: ["payroll-readiness"] }),
        queryClient.invalidateQueries({ queryKey: ["annual-tax"] }),
      ]);
      onRecorded?.(review);
      onClose();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("review_title")}
      subtitle={t("review_subtitle", { subject: subject.label })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" type="button" onClick={onClose} disabled={busy}>{t("close")}</button>
          <button
            className="btn primary"
            type="submit"
            form="record-review-form"
            disabled={busy || !reviewerName || !reference || !reviewedOn || !password}
          >
            <ShieldCheck size={14} /> {busy ? t("common_saving") : t("review_submit")}
          </button>
        </>
      }
    >
      <form id="record-review-form" className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <div className="notice">
          <ShieldCheck size={15} />
          <div>{t("review_attestation")}</div>
        </div>
        {subject.contentHash ? (
          <div className="mono small faint">
            {t("review_hash", { hash: subject.contentHash })}
          </div>
        ) : null}
        <div className="form-grid">
          <Field label={t("review_reviewer_name")}>
            <input value={reviewerName} onChange={(event) => setReviewerName(event.target.value)} autoFocus />
          </Field>
          <Field label={t("review_reviewer_firm")}>
            <input value={reviewerFirm} onChange={(event) => setReviewerFirm(event.target.value)} />
          </Field>
          <Field label={t("review_reference")} hint={t("review_reference_hint")}>
            <input value={reference} onChange={(event) => setReference(event.target.value)} />
          </Field>
          <Field label={t("review_reviewed_on")}>
            <input type="date" value={reviewedOn} onChange={(event) => setReviewedOn(event.target.value)} />
          </Field>
        </div>
        <Field label={t("review_note")}>
          <textarea value={note} onChange={(event) => setNote(event.target.value)} rows={3} />
        </Field>
        <Field label={t("review_password")} hint={t("review_password_hint")}>
          <PasswordField value={password} onChange={setPassword} />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

export function StatutoryPacketDialog({ onClose }: { onClose: () => void }) {
  const t = useT();
  const [path, setPath] = useState("statutory-review.xlsx");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<StatutoryPacketExport | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      let target = path;
      if (isDesktop) {
        const picked = await command<string | null>("pick_save_file", {
          default_name: path,
          filter_name: "Excel workbook",
          extension: "xlsx",
        });
        if (!picked) {
          setBusy(false);
          return;
        }
        target = picked;
        setPath(picked);
      }
      const exported = await command<StatutoryPacketExport>("export_statutory_packet", { path: target });
      setResult(exported);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("review_export_title")}
      subtitle={t("review_export_subtitle")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" type="button" onClick={onClose} disabled={busy}>{t("close")}</button>
          <button className="btn primary" type="submit" form="statutory-packet-form" disabled={busy || !path}>
            <FileCheck2 size={14} /> {busy ? t("common_saving") : t("review_export")}
          </button>
        </>
      }
    >
      <form id="statutory-packet-form" className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <div className="notice">
          <FileCheck2 size={15} />
          <div>{t("review_export_hint")}</div>
        </div>
        <Field label={t("pay_destination")} hint={t("review_export_path_hint")}>
          <input value={path} onChange={(event) => setPath(event.target.value)} autoFocus />
        </Field>
        {result ? (
          <div className="notice">
            <CheckCircle2 size={15} />
            <div>
              {t("review_export_result", { xlsx: result.xlsx_path, json: result.json_path })}
              <div className="mono" style={{ marginTop: 3 }}>
                {t("review_hash", { hash: result.packet_hash })}
              </div>
            </div>
          </div>
        ) : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}
