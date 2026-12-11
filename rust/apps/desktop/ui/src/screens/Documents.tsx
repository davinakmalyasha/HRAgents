import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { CheckCircle2, Download, Eye, FileText, Plus, Upload } from "lucide-react";
import { command, commandRaw, formatDateTime } from "../api";
import type { Document, DocumentBytes, DocumentOwnerType, DocumentRequest } from "../types";
import { ErrorBox, Field, Modal, ReasonDialog, StatusPill, errorMessage } from "../components/ui";
import { useT } from "../i18n";

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

export function DocumentVault({
  ownerType,
  ownerId,
  ownerLabel,
  onError,
  readOnly = false,
}: {
  ownerType: DocumentOwnerType;
  ownerId: string;
  ownerLabel: string;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const fileRef = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [expiry, setExpiry] = useState("");
  const [preview, setPreview] = useState<PreviewBytes | null>(null);
  const [previewOpen, setPreviewOpen] = useState(false);

  const documents = useQuery({
    queryKey: ["documents", ownerType, ownerId],
    queryFn: () =>
      command<Document[]>("list_documents", { owner_type: ownerType, owner_id: ownerId }),
  });

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["documents", ownerType, ownerId] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  async function upload(file: File) {
    if (readOnly) return;
    setBusy(true);
    onError(null);
    try {
      const buffer = new Uint8Array(await file.arrayBuffer());
      let binary = "";
      const chunk = 8192;
      for (let i = 0; i < buffer.length; i += chunk) {
        binary += String.fromCharCode(...buffer.slice(i, i + chunk));
      }
      await command<Document>("upload_document", {
        owner_type: ownerType,
        owner_id: ownerId,
        filename: file.name,
        mime_type: file.type || "application/octet-stream",
        base64: btoa(binary),
        expires_on: expiry || null,
      });
      setExpiry("");
      await refresh();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
      if (fileRef.current) fileRef.current.value = "";
    }
  }

  async function openPreview(document: Document) {
    setBusy(true);
    onError(null);
    try {
      const bytes = await loadDocumentBytes(document);
      setPreview({ document, bytes, size_bytes: bytes.length });
      setPreviewOpen(true);
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function verify(document: Document) {
    if (readOnly) return;
    setBusy(true);
    onError(null);
    try {
      await command<Document>("verify_document", { document_id: document.id });
      await refresh();
    } catch (caught) {
      onError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  const list = documents.data ?? [];

  return (
    <div className="grid" style={{ gap: 12 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <div style={{ fontWeight: 620 }}>
          {t("documents_title", { owner: ownerLabel })}{" "}
          <span className="pill">{list.length}</span>
        </div>
        <div className="row" style={{ gap: 8 }}>
          <input
            type="date"
            value={expiry}
            onChange={(event) => setExpiry(event.target.value)}
            aria-label={t("documents_expiry_aria")}
            title={t("documents_expiry_title")}
            style={{ width: 145 }}
          />
          <input
            ref={fileRef}
            type="file"
            style={{ display: "none" }}
            aria-label={t("documents_choose_file_aria")}
            onChange={(event) => {
              const file = event.target.files?.[0];
              if (file) void upload(file);
            }}
          />
          <button className="btn sm" disabled={busy || readOnly} title={readOnly ? t("role_readonly_note") : undefined} onClick={() => fileRef.current?.click()}>
            <Upload size={13} /> {t("common_upload")}
          </button>
        </div>
      </div>

      {list.length === 0 ? (
        <div className="small muted">
          {t("documents_empty")}
        </div>
      ) : (
        <div className="card">
          {list.map((document) => (
            <div className="list-row" key={document.id}>
              <span className="icon-box">
                <FileText size={15} />
              </span>
              <div className="grow">
                <div className="title">{document.filename}</div>
                <div className="meta">
                  {document.mime_type} · {formatBytes(document.size_bytes)} · {t("documents_uploaded", { date: formatDateTime(document.uploaded_at) })}
                  {document.expires_on ? ` · ${t("documents_expires", { date: document.expires_on })}` : ""}
                </div>
                <div className="mono faint" style={{ marginTop: 2 }}>
                  sha256 {document.sha256.slice(0, 20)}…
                </div>
              </div>
              <StatusPill
                tone={document.status === "verified" ? "ok" : document.status === "pending" ? "warn" : "bad"}
                label={document.status}
              />
              <span className="row" style={{ gap: 6 }}>
                <button className="btn sm" disabled={busy} onClick={() => openPreview(document)}>
                  <Eye size={13} /> {t("common_preview")}
                </button>
                {document.status === "pending" ? (
                  <button className="btn sm" disabled={busy || readOnly} title={readOnly ? t("role_readonly_note") : undefined} onClick={() => verify(document)}>
                    <CheckCircle2 size={13} /> {t("common_verify")}
                  </button>
                ) : null}
              </span>
            </div>
          ))}
        </div>
      )}

      {previewOpen && preview ? (
        <Modal
          title={preview.document.filename}
          subtitle={`${preview.document.mime_type} · ${formatBytes(preview.size_bytes)}`}
          onClose={() => setPreviewOpen(false)}
          wide
          footer={
            <PreviewDownload document={preview.document} bytes={preview.bytes} />
          }
        >
          <PreviewBody preview={preview} />
        </Modal>
      ) : null}
    </div>
  );
}

export type PreviewBytes = {
  document: Document;
  bytes: Uint8Array;
  size_bytes: number;
};

/** Load a document's decrypted bytes (raw command with base64 fallback). */
export async function loadDocumentBytes(document: Document): Promise<Uint8Array> {
  try {
    return await commandRaw("read_document_raw", { document_id: document.id });
  } catch {
    const fallback = await command<DocumentBytes>("read_document", {
      document_id: document.id,
    });
    const binary = atob(fallback.base64);
    const bytes = new Uint8Array(binary.length);
    for (let index = 0; index < binary.length; index += 1) {
      bytes[index] = binary.charCodeAt(index);
    }
    return bytes;
  }
}

export function PreviewDownload({ document, bytes }: { document: Document; bytes: Uint8Array }) {
  const t = useT();
  const url = useObjectUrl(bytes, document.mime_type);
  return (
    <a
      className="btn sm"
      style={{ textDecoration: "none", pointerEvents: url ? "auto" : "none" }}
      href={url ?? "#"}
      download={document.filename}
    >
      <Download size={13} /> {t("documents_download_file", { name: document.filename })}
    </a>
  );
}

function useObjectUrl(bytes: Uint8Array, mimeType: string): string | null {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    const copy = new Uint8Array(bytes.byteLength);
    copy.set(bytes);
    const blob = new Blob([copy.buffer], { type: mimeType || "application/octet-stream" });
    const objectUrl = URL.createObjectURL(blob);
    setUrl(objectUrl);
    return () => URL.revokeObjectURL(objectUrl);
  }, [bytes, mimeType]);
  return url;
}

export function PreviewBody({ preview }: { preview: PreviewBytes }) {
  const t = useT();
  const { document, bytes } = preview;
  const url = useObjectUrl(bytes, document.mime_type);
  if (document.mime_type.startsWith("image/")) {
    return url ? (
      <img
        src={url}
        alt={document.filename}
        style={{ maxWidth: "100%", borderRadius: 8, border: "1px solid var(--line)" }}
      />
    ) : (
      <div className="small muted">{t("common_loading_preview")}</div>
    );
  }
  if (document.mime_type.startsWith("text/") || document.mime_type === "application/json") {
    try {
      const text = new TextDecoder().decode(bytes);
      return (
        <pre
          className="small"
          style={{
            whiteSpace: "pre-wrap",
            background: "var(--surface-muted)",
            border: "1px solid var(--line)",
            borderRadius: 8,
            padding: 12,
            maxHeight: 320,
            overflow: "auto",
            margin: 0,
          }}
        >
          {text.slice(0, 8000)}
        </pre>
      );
    } catch {
      return <div className="small muted">{t("documents_decode_error")}</div>;
    }
  }
  if (document.mime_type === "application/pdf") {
    return <PdfPreview document={document} url={url} />;
  }
  return (
    <div className="grid" style={{ gap: 10 }}>
      <div className="small muted">
        {t("documents_no_inline", { type: document.mime_type })}
      </div>
      <a
        className="btn sm"
        style={{ width: "fit-content", textDecoration: "none", pointerEvents: url ? "auto" : "none" }}
        href={url ?? "#"}
        download={document.filename}
      >
        <Download size={13} /> {t("documents_download_file", { name: document.filename })}
      </a>
    </div>
  );
}

function PdfPreview({ document, url }: { document: Document; url: string | null }) {
  const t = useT();
  return (
    <div className="grid" style={{ gap: 10 }}>
      {!url ? (
        <div className="small muted">{t("documents_pdf_error")}</div>
      ) : (
        <iframe
          title={t("documents_preview_title", { name: document.filename })}
          src={url}
          style={{ width: "100%", height: 480, border: "1px solid var(--line)", borderRadius: 8 }}
        />
      )}
      <a
        className="btn sm"
        style={{ width: "fit-content", textDecoration: "none", pointerEvents: url ? "auto" : "none" }}
        href={url ?? "#"}
        download={document.filename}
      >
        <Download size={13} /> {t("documents_download_file", { name: document.filename })}
      </a>
    </div>
  );
}

export function DocumentRequests({
  employeeId,
  employeeName,
  onError,
}: {
  employeeId: string;
  employeeName: string;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [documentType, setDocumentType] = useState("KTP");
  const [dueOn, setDueOn] = useState("");
  const [busy, setBusy] = useState(false);
  const [localError, setLocalError] = useState<string | null>(null);
  const [rejecting, setRejecting] = useState<DocumentRequest | null>(null);

  const requests = useQuery({
    queryKey: ["document-requests", employeeId],
    queryFn: () =>
      command<DocumentRequest[]>("list_document_requests", { employee_id: employeeId }),
  });
  const documents = useQuery({
    queryKey: ["documents", "employee", employeeId],
    queryFn: () =>
      command<Document[]>("list_documents", {
        owner_type: "employee",
        owner_id: employeeId,
      }),
  });

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["document-requests", employeeId] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  function fail(message: string) {
    setLocalError(message);
    onError(message);
  }

  async function create(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setLocalError(null);
    onError(null);
    try {
      await command<DocumentRequest>("create_document_request", {
        employee_id: employeeId,
        document_type: documentType,
        due_on: dueOn || null,
      });
      await refresh();
    } catch (caught) {
      fail(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function verify(request: DocumentRequest) {
    setBusy(true);
    setLocalError(null);
    onError(null);
    try {
      await command<DocumentRequest>("verify_document_request", { request_id: request.id });
      await refresh();
    } catch (caught) {
      fail(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function attach(request: DocumentRequest, documentId: string) {
    if (!documentId) return;
    setBusy(true);
    setLocalError(null);
    onError(null);
    try {
      await command("attach_document_request", {
        request_id: request.id,
        document_id: documentId,
      });
      await refresh();
      await queryClient.invalidateQueries({ queryKey: ["documents", "employee", employeeId] });
    } catch (caught) {
      fail(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function rejectWithReason(request: DocumentRequest, reason: string) {
    setLocalError(null);
    onError(null);
    await command("reject_document_request", { request_id: request.id, reason });
    await refresh();
  }

  const list = requests.data ?? [];

  return (
    <div className="grid" style={{ gap: 12, marginTop: 18 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <div style={{ fontWeight: 620 }}>
          {t("document_requests_title", { name: employeeName })} <span className="pill">{list.length}</span>
        </div>
      </div>
      <form className="form-grid" onSubmit={create}>
        <Field label={t("document_request_type")}>
          <select value={documentType} onChange={(event) => setDocumentType(event.target.value)}>
            <option>KTP</option>
            <option>NPWP</option>
            <option value="BPJS card">{t("document_type_bpjs_card")}</option>
            <option value="Diploma">{t("document_type_diploma")}</option>
            <option value="Contract">{t("document_type_contract")}</option>
            <option value="Medical certificate">{t("document_type_medical")}</option>
          </select>
        </Field>
        <Field label={t("document_request_due")}>
          <input type="date" value={dueOn} onChange={(event) => setDueOn(event.target.value)} />
        </Field>
        <div className="span-2">
          <button className="btn sm" type="submit" disabled={busy || !documentType}>
            <Plus size={13} /> {t("document_request_create")}
          </button>
        </div>
        {localError ? (
          <div className="span-2">
            <ErrorBox>{localError}</ErrorBox>
          </div>
        ) : null}
      </form>
      {list.length === 0 ? (
        <div className="small muted">
          {t("document_requests_empty")}
        </div>
      ) : (
        <div className="card">
          {list.map((request) => (
            <div className="list-row" key={request.id}>
              <span className="icon-box">
                <FileText size={15} />
              </span>
              <div className="grow">
                <div className="title">{request.document_type}</div>
                <div className="meta">
                  {t("document_request_requested", { date: formatDateTime(request.requested_at) })}
                  {request.due_on ? ` · ${t("document_request_due_on", { date: request.due_on })}` : ""}
                  {request.note ? ` · ${request.note}` : ""}
                </div>
              </div>
              <StatusPill
                tone={
                  request.status === "verified"
                    ? "ok"
                    : request.status === "requested" || request.status === "uploaded"
                      ? "warn"
                      : "bad"
                }
                label={request.status}
              />
              {request.status === "requested" || request.status === "rejected" ? (
                <select
                  aria-label={t("document_request_attach_aria", { type: request.document_type })}
                  defaultValue=""
                  disabled={busy || (documents.data ?? []).length === 0}
                  onChange={(event) => void attach(request, event.target.value)}
                  style={{ maxWidth: 180 }}
                >
                  <option value="">{t("document_request_attach")}</option>
                  {(documents.data ?? []).map((document) => (
                    <option key={document.id} value={document.id}>{document.filename}</option>
                  ))}
                </select>
              ) : null}
              {request.status === "uploaded" ? (
                <button className="btn sm" disabled={busy} onClick={() => verify(request)}>
                  <CheckCircle2 size={13} /> {t("common_verify")}
                </button>
              ) : null}
              {request.status === "uploaded" ? (
                <button className="btn ghost sm" disabled={busy} onClick={() => setRejecting(request)}>
                  {t("common_reject")}
                </button>
              ) : null}
            </div>
          ))}
        </div>
      )}
      {rejecting ? (
        <ReasonDialog
          title={t("common_reject")}
          body={t("document_request_reject_prompt")}
          confirmLabel={t("common_reject")}
          danger
          minLength={5}
          onSubmit={async (reason) => rejectWithReason(rejecting, reason)}
          onClose={() => setRejecting(null)}
        />
      ) : null}
    </div>
  );
}
