import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Eye, FileText, FileUp, FolderOpen, Trash2 } from "lucide-react";
import { businessToday, command } from "../api";
import type { Document, SessionView } from "../types";
import type { Surface } from "../nav";
import { canAdmin } from "../roles";
import { ErrorBox, Field, Modal, QueryState, ReasonDialog, StatusPill, errorMessage, useToast } from "../components/ui";
import { VirtualList } from "../components/VirtualList";
import { loadDocumentBytes, PreviewBody, PreviewDownload, type PreviewBytes } from "./Documents";
import { formatDateTime } from "../api";
import { useT } from "../i18n";

function readFileBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result ?? "");
      const comma = result.indexOf(",");
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.onerror = () => reject(reader.error ?? new Error("Unable to read the selected file"));
    reader.readAsDataURL(file);
  });
}

function formatBytes(value: number): string {
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`;
  return `${(value / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * Company-wide document vault: full-text search over every encrypted
 * document (filenames and owners), recent-first when the box is empty,
 * with status/owner/expiry filters. Rows open a modal preview or jump to
 * the owning employee/candidate record.
 */
export function DocumentsVault({ onNavigate }: { onNavigate: (surface: Surface, id?: string) => void }) {
  const t = useT();
  const toast = useToast();
  const [text, setText] = useState("");
  const [query, setQuery] = useState("");
  const [ownerFilter, setOwnerFilter] = useState("");
  const [statusFilter, setStatusFilter] = useState("");
  const [expiringOnly, setExpiringOnly] = useState(false);
  const [deleteFor, setDeleteFor] = useState<Document | null>(null);
  const [replaceFor, setReplaceFor] = useState<Document | null>(null);
  const [replaceFile, setReplaceFile] = useState<File | null>(null);
  const [replaceFilename, setReplaceFilename] = useState("");
  const [replaceMime, setReplaceMime] = useState("");
  const [replaceExpiresOn, setReplaceExpiresOn] = useState("");
  const [replaceTags, setReplaceTags] = useState("");
  const [replaceReason, setReplaceReason] = useState("");
  const [replaceError, setReplaceError] = useState<string | null>(null);
  const queryClient = useQueryClient();
  const session = useQuery({
    queryKey: ["session"],
    queryFn: () => command<SessionView>("current_session"),
    retry: false,
  });
  const canDelete = canAdmin(session.data?.role);
  const [preview, setPreview] = useState<PreviewBytes | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => setQuery(text.trim()), 300);
    return () => window.clearTimeout(timer);
  }, [text]);

  const horizon = (() => {
    const date = new Date(`${businessToday()}T00:00:00Z`);
    date.setUTCDate(date.getUTCDate() + 30);
    return date.toISOString().slice(0, 10);
  })();

  // Filters run server-side (before the result limit), so a filtered
  // vault never hides matches behind the newest unfiltered 200 rows.
  const results = useQuery({
    queryKey: ["document-search", query, ownerFilter, statusFilter, expiringOnly],
    queryFn: () =>
      command<Document[]>("search_documents", {
        query,
        limit: 200,
        owner_type: ownerFilter || null,
        status: statusFilter || null,
        expires_before: expiringOnly ? horizon : null,
      }),
  });

  const filtered = results.data ?? [];

  async function openPreview(doc: Document) {
    setBusy(true);
    setError(null);
    try {
      const bytes = await loadDocumentBytes(doc);
      setPreview({ document: doc, bytes, size_bytes: bytes.length });
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  function openOwner(doc: Document) {
    if (doc.owner_type === "candidate") onNavigate("hire", doc.owner_id);
    else if (doc.owner_type === "payroll_run") onNavigate("pay", doc.owner_id);
    else if (doc.owner_type === "company") onNavigate("settings");
    else onNavigate("people", doc.owner_id);
  }

  function openReplace(doc: Document) {
    setReplaceFor(doc);
    setReplaceFile(null);
    setReplaceFilename(doc.filename);
    setReplaceMime(doc.mime_type);
    setReplaceExpiresOn(doc.expires_on ?? "");
    setReplaceTags(doc.tags.join(", "));
    setReplaceReason("");
    setReplaceError(null);
  }

  async function submitReplace(event: React.FormEvent) {
    event.preventDefault();
    if (!replaceFor || !replaceFile) return;
    setBusy(true);
    setReplaceError(null);
    try {
      let base64: string;
      try {
        base64 = await readFileBase64(replaceFile);
      } catch {
        throw new Error(t("doc_replace_read_failed"));
      }
      await command<Document>("replace_document", {
        document_id: replaceFor.id,
        filename: replaceFilename.trim() || replaceFile.name,
        mime_type: replaceMime.trim() || replaceFile.type || "application/octet-stream",
        base64,
        expires_on: replaceExpiresOn || null,
        tags: replaceTags
          .split(",")
          .map((tag) => tag.trim())
          .filter(Boolean),
        reason: replaceReason.trim(),
      });
      if (preview?.document.id === replaceFor.id) setPreview(null);
      setReplaceFor(null);
      toast.ok(t("doc_replace_done"));
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["document-search"] }),
        queryClient.invalidateQueries({ queryKey: ["today"] }),
      ]);
    } catch (caught) {
      setReplaceError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_documents")}</h1>
          <p>{t("vault_subtitle")}</p>
        </div>
      </div>

      {error ? (
        <div style={{ marginBottom: 12 }}>
          <ErrorBox>{error}</ErrorBox>
        </div>
      ) : null}

      <section className="card" style={{ overflow: "hidden" }}>
        <div className="card-head">
          <h2>{t("vault_title")}</h2>
          <span className="sub">
            {t("hire_showing_count", { shown: filtered.length, total: (results.data ?? []).length })}
            {(results.data ?? []).length >= 200 ? ` · ${t("vault_cap_note")}` : ""}
          </span>
          <span style={{ marginLeft: "auto" }} className="row">
            <input
              type="search"
              value={text}
              onChange={(event) => setText(event.target.value)}
              placeholder={t("vault_search_placeholder")}
              aria-label={t("vault_search_placeholder")}
              style={{ width: 260 }}
            />
            <select value={ownerFilter} onChange={(event) => setOwnerFilter(event.target.value)} aria-label={t("vault_owner_filter")}>
              <option value="">{t("vault_owner_all")}</option>
              <option value="employee">{t("vault_owner_employee")}</option>
              <option value="candidate">{t("vault_owner_candidate")}</option>
              <option value="company">{t("vault_owner_company")}</option>
              <option value="payroll_run">{t("vault_owner_payroll")}</option>
            </select>
            <select value={statusFilter} onChange={(event) => setStatusFilter(event.target.value)} aria-label={t("vault_status_filter")}>
              <option value="">{t("vault_status_all")}</option>
              <option value="pending">{t("status_pending")}</option>
              <option value="verified">{t("status_verified")}</option>
              <option value="rejected">{t("status_rejected")}</option>
              <option value="expired">{t("status_expired")}</option>
            </select>
            <label className="row small" style={{ gap: 6 }}>
              <input type="checkbox" checked={expiringOnly} onChange={(event) => setExpiringOnly(event.target.checked)} />
              {t("vault_expiring_soon")}
            </label>
          </span>
        </div>

        <QueryState
          isLoading={results.isLoading}
          isError={results.isError}
          error={results.error}
          onRetry={() => void results.refetch()}
          empty={filtered.length === 0}
          emptyTitle={query ? t("vault_no_matches") : t("vault_empty")}
          emptyBody={query ? undefined : t("vault_empty_body")}
        >
          <VirtualList
            items={filtered}
            getKey={(doc) => doc.id}
            ariaLabel={t("vault_title")}
            height={520}
            estimateSize={64}
            renderRow={(doc) => (
              <div className="list-row" style={{ borderBottom: "1px solid var(--line)" }}>
                <span className="icon-box"><FileText size={15} /></span>
                <div className="grow" style={{ minWidth: 0 }}>
                  <div className="title" style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{doc.filename}</div>
                  <div className="meta">
                    {doc.owner_type} · {doc.mime_type} · {formatBytes(doc.size_bytes)} · {t("documents_uploaded", { date: formatDateTime(doc.uploaded_at) })}
                    {doc.expires_on ? ` · ${t("documents_expires", { date: doc.expires_on })}` : ""}
                  </div>
                  <div className="mono faint" style={{ marginTop: 2, fontSize: 10.5, wordBreak: "break-all" }} title={doc.sha256}>
                    sha256 {doc.sha256}
                  </div>
                </div>
                <StatusPill
                  tone={doc.status === "verified" ? "ok" : doc.status === "pending" ? "warn" : "bad"}
                  label={doc.status}
                />
                <span className="row" style={{ gap: 6 }}>
                  <button className="btn sm" disabled={busy} onClick={() => void openPreview(doc)}>
                    <Eye size={13} /> {t("common_preview")}
                  </button>
                  <button className="btn sm" disabled={busy} onClick={() => openOwner(doc)}>
                    <FolderOpen size={13} /> {t("vault_open_owner")}
                  </button>
                  {canDelete ? (
                    <>
                      <button
                        className="btn sm"
                        disabled={busy}
                        aria-label={t("doc_replace_action")}
                        title={t("doc_replace_action")}
                        onClick={() => openReplace(doc)}
                      >
                        <FileUp size={13} /> {t("doc_replace_action")}
                      </button>
                      <button
                        className="btn ghost sm"
                        disabled={busy}
                        aria-label={t("documents_delete")}
                        title={t("documents_delete")}
                        onClick={() => setDeleteFor(doc)}
                      >
                        <Trash2 size={13} />
                      </button>
                    </>
                  ) : null}
                </span>
              </div>
            )}
          />
        </QueryState>
      </section>

      {deleteFor ? (
        <ReasonDialog
          title={t("documents_delete")}
          confirmLabel={t("documents_delete")}
          danger
          minLength={5}
          reasonLabel={t("documents_delete_reason")}
          onClose={() => setDeleteFor(null)}
          onSubmit={async (reason) => {
            await command("delete_document", { document_id: deleteFor.id, reason });
            if (preview?.document.id === deleteFor.id) setPreview(null);
            setDeleteFor(null);
            await queryClient.invalidateQueries({ queryKey: ["document-search"] });
          }}
        />
      ) : null}
      {preview ? (
        <Modal
          title={preview.document.filename}
          subtitle={`${preview.document.owner_type} · ${preview.document.mime_type} · ${formatBytes(preview.size_bytes)}`}
          onClose={() => setPreview(null)}
          wide
          footer={<PreviewDownload document={preview.document} bytes={preview.bytes} />}
        >
          <PreviewBody preview={preview} />
        </Modal>
      ) : null}
      {replaceFor ? (
        <Modal
          title={t("doc_replace_title")}
          subtitle={replaceFor.filename}
          onClose={() => setReplaceFor(null)}
          footer={
            <>
              <button
                className="btn"
                type="button"
                onClick={() => setReplaceFor(null)}
                disabled={busy}
              >
                {t("cancel")}
              </button>
              <button
                className="btn primary"
                type="submit"
                form="doc-replace-form"
                disabled={
                  busy || !replaceFile || replaceReason.trim().length < 5
                }
              >
                {busy ? t("common_saving") : t("doc_replace_confirm")}
              </button>
            </>
          }
        >
          <form
            id="doc-replace-form"
            className="grid"
            style={{ gap: 10 }}
            onSubmit={submitReplace}
          >
            <div className="small muted">{t("doc_replace_hint")}</div>
            <Field label={t("doc_replace_file")}>
              <input
                type="file"
                key={replaceFor.id}
                required
                onChange={(event) => {
                  const file = event.target.files?.[0] ?? null;
                  setReplaceFile(file);
                  if (file) {
                    if (!replaceFilename.trim() || replaceFilename === replaceFor.filename) {
                      setReplaceFilename(file.name);
                    }
                    if (file.type) setReplaceMime(file.type);
                  }
                }}
              />
            </Field>
            <div className="form-grid">
              <Field label={t("doc_replace_filename")}>
                <input
                  value={replaceFilename}
                  onChange={(event) => setReplaceFilename(event.target.value)}
                />
              </Field>
              <Field label={t("doc_replace_mime")}>
                <input
                  value={replaceMime}
                  onChange={(event) => setReplaceMime(event.target.value)}
                />
              </Field>
              <Field label={t("doc_replace_expires")}>
                <input
                  type="date"
                  value={replaceExpiresOn}
                  onChange={(event) => setReplaceExpiresOn(event.target.value)}
                />
              </Field>
              <Field label={t("doc_replace_tags")} hint={t("doc_replace_tags_hint")}>
                <input
                  value={replaceTags}
                  onChange={(event) => setReplaceTags(event.target.value)}
                />
              </Field>
            </div>
            <Field label={t("doc_replace_reason")} hint={t("doc_replace_reason_hint")}>
              <textarea
                value={replaceReason}
                onChange={(event) => setReplaceReason(event.target.value)}
                rows={2}
                required
                minLength={5}
              />
            </Field>
            {replaceError ? <ErrorBox>{replaceError}</ErrorBox> : null}
          </form>
        </Modal>
      ) : null}
    </>
  );
}
