import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Eye, FileText, FolderOpen, Trash2 } from "lucide-react";
import { businessToday, command } from "../api";
import type { Document, SessionView } from "../types";
import type { Surface } from "../nav";
import { canAdmin } from "../roles";
import { ErrorBox, Modal, QueryState, ReasonDialog, StatusPill, errorMessage } from "../components/ui";
import { VirtualList } from "../components/VirtualList";
import { loadDocumentBytes, PreviewBody, PreviewDownload, type PreviewBytes } from "./Documents";
import { formatDateTime } from "../api";
import { useT } from "../i18n";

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
  const [text, setText] = useState("");
  const [query, setQuery] = useState("");
  const [ownerFilter, setOwnerFilter] = useState("");
  const [statusFilter, setStatusFilter] = useState("");
  const [expiringOnly, setExpiringOnly] = useState(false);
  const [deleteFor, setDeleteFor] = useState<Document | null>(null);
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
                    <button
                      className="btn ghost sm"
                      disabled={busy}
                      aria-label={t("documents_delete")}
                      title={t("documents_delete")}
                      onClick={() => setDeleteFor(doc)}
                    >
                      <Trash2 size={13} />
                    </button>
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
    </>
  );
}
