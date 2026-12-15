import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { MessagesSquare } from "lucide-react";
import { command, formatDateTime } from "../api";
import type { ComplaintDetailView, ComplaintView, SessionView } from "../types";
import { canMutate } from "../roles";
import { ErrorBox, Field, QueryState, StatusPill, errorMessage, useToast } from "../components/ui";
import { useT, type StringKey } from "../i18n";

const STATUS_KEYS: Record<ComplaintView["status"], StringKey> = {
  open: "complaint_status_open",
  in_review: "complaint_status_in_review",
  resolved: "complaint_status_resolved",
  rejected: "complaint_status_rejected",
};

const STATUS_TONES: Record<ComplaintView["status"], "info" | "warn" | "ok" | "bad"> = {
  open: "info",
  in_review: "warn",
  resolved: "ok",
  rejected: "bad",
};

const CATEGORY_KEYS: Record<string, StringKey> = {
  attendance: "complaint_category_attendance",
  payroll: "complaint_category_payroll",
  workplace: "complaint_category_workplace",
  management: "complaint_category_management",
  other: "complaint_category_other",
};

const FILTERS = ["all", "open", "in_review", "resolved", "rejected"] as const;

export function Complaints({ session }: { session?: SessionView }) {
  const readOnly = !canMutate(session?.role);
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [filter, setFilter] = useState<(typeof FILTERS)[number]>("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [replyBody, setReplyBody] = useState("");
  const [replyStatus, setReplyStatus] = useState("");
  const [replyBusy, setReplyBusy] = useState(false);
  const [replyError, setReplyError] = useState<string | null>(null);

  const complaints = useQuery({
    queryKey: ["complaints", filter],
    queryFn: () =>
      command<ComplaintView[]>("list_complaints", {
        status: filter === "all" ? null : filter,
      }),
  });
  const list = complaints.data ?? [];

  const detail = useQuery({
    queryKey: ["complaint-detail", selectedId],
    queryFn: () =>
      command<ComplaintDetailView>("complaint_detail", { complaint_id: selectedId! }),
    enabled: Boolean(selectedId),
  });
  const detailData = detail.data;
  const closed =
    detailData?.complaint.status === "resolved" || detailData?.complaint.status === "rejected";

  function categoryLabel(category: string): string {
    const key = CATEGORY_KEYS[category];
    return key ? t(key) : category.replaceAll("_", " ");
  }

  function selectComplaint(id: string) {
    setSelectedId(id);
    setReplyBody("");
    setReplyStatus("");
    setReplyError(null);
  }

  async function submitReply(event: React.FormEvent) {
    if (readOnly || !selectedId) return;
    event.preventDefault();
    const body = replyBody.trim();
    if (!body && !replyStatus) return;
    setReplyBusy(true);
    setReplyError(null);
    try {
      const updated = await command<ComplaintDetailView>("reply_complaint", {
        input: {
          complaint_id: selectedId,
          body: body || null,
          status: replyStatus || null,
        },
      });
      queryClient.setQueryData(["complaint-detail", selectedId], updated);
      setReplyBody("");
      setReplyStatus("");
      toast.ok(t("complaints_reply_sent"));
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["complaint-detail", selectedId] }),
        queryClient.invalidateQueries({ queryKey: ["complaints"] }),
      ]);
    } catch (caught) {
      setReplyError(errorMessage(caught));
    } finally {
      setReplyBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_complaints")}</h1>
          <p>{t("complaints_subtitle")}</p>
        </div>
        <div className="page-actions">
          <label className="small">
            {t("complaints_filter")}{" "}
            <select
              value={filter}
              onChange={(event) => setFilter(event.target.value as (typeof FILTERS)[number])}
              aria-label={t("complaints_filter")}
            >
              <option value="all">{t("complaints_filter_all")}</option>
              <option value="open">{t("complaint_status_open")}</option>
              <option value="in_review">{t("complaint_status_in_review")}</option>
              <option value="resolved">{t("complaint_status_resolved")}</option>
              <option value="rejected">{t("complaint_status_rejected")}</option>
            </select>
          </label>
        </div>
      </div>

      <div className="grid two-col">
        <section className="card">
          <div className="card-head">
            <MessagesSquare size={15} />
            <h2>{t("complaints_list_title")}</h2>
          </div>
          <QueryState
            isLoading={complaints.isLoading}
            isError={complaints.isError}
            error={complaints.error}
            onRetry={() => void complaints.refetch()}
            empty={list.length === 0}
            emptyTitle={t("complaints_empty_title")}
            emptyBody={t("complaints_empty_body")}
          >
            <div>
              {list.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className="list-row"
                  aria-pressed={selectedId === item.id}
                  onClick={() => selectComplaint(item.id)}
                  style={{
                    width: "100%",
                    textAlign: "left",
                    cursor: "pointer",
                    borderRadius: 8,
                    border: selectedId === item.id ? "1px solid var(--accent-ink)" : undefined,
                    background: selectedId === item.id ? "var(--row-hover)" : "transparent",
                    alignItems: "flex-start",
                  }}
                >
                  <span className="icon-box">
                    <MessagesSquare size={14} />
                  </span>
                  <span className="grow" style={{ display: "grid", gap: 2 }}>
                    <span className="title wrap" style={{ display: "block" }}>{item.title}</span>
                    <span className="meta wrap" style={{ display: "block" }}>
                      {categoryLabel(item.category)} ·{" "}
                      {item.anonymous
                        ? t("complaints_anonymous")
                        : `${item.employee_name}${item.employee_no ? ` · ${item.employee_no}` : ""}`}
                    </span>
                    <span className="small faint" style={{ display: "block" }}>
                      {formatDateTime(item.updated_at)} ·{" "}
                      {t("complaints_message_count", { count: item.message_count })}
                    </span>
                  </span>
                  <StatusPill tone={STATUS_TONES[item.status]} label={t(STATUS_KEYS[item.status])} />
                </button>
              ))}
            </div>
          </QueryState>
        </section>

        <section className="card">
          <div className="card-head">
            <MessagesSquare size={15} />
            <h2>{t("complaints_detail_title")}</h2>
          </div>
          {!selectedId ? (
            <div className="empty">{t("complaints_pick_hint")}</div>
          ) : (
            <QueryState
              isLoading={detail.isLoading}
              isError={detail.isError}
              error={detail.error}
              onRetry={() => void detail.refetch()}
            >
              {detailData ? (
                <div className="card-pad grid" style={{ gap: 12 }}>
                  <div className="row" style={{ justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                    <div style={{ fontWeight: 650, fontSize: 15 }}>{detailData.complaint.title}</div>
                    <StatusPill
                      tone={STATUS_TONES[detailData.complaint.status]}
                      label={t(STATUS_KEYS[detailData.complaint.status])}
                    />
                  </div>
                  <div className="small muted">
                    {categoryLabel(detailData.complaint.category)} ·{" "}
                    {detailData.complaint.anonymous
                      ? t("complaints_anonymous")
                      : `${detailData.complaint.employee_name}${
                          detailData.complaint.employee_no
                            ? ` (${detailData.complaint.employee_no})`
                            : ""
                        }`}{" "}
                    · {formatDateTime(detailData.complaint.created_at)}
                  </div>
                  <div className="small" style={{ whiteSpace: "pre-wrap" }}>
                    {detailData.complaint.body}
                  </div>

                  <div>
                    <div className="small" style={{ fontWeight: 620, marginBottom: 6 }}>
                      {t("complaints_thread_title")}
                    </div>
                    {detailData.messages.length === 0 ? (
                      <div className="small faint">{t("complaints_no_messages")}</div>
                    ) : (
                      <div className="grid" style={{ gap: 8 }}>
                        {detailData.messages.map((message) => {
                          const fromHr = message.author === "hr";
                          return (
                            <div
                              key={message.id}
                              style={{
                                display: "grid",
                                gap: 2,
                                justifyItems: fromHr ? "end" : "start",
                              }}
                            >
                              <div
                                style={{
                                  maxWidth: "88%",
                                  padding: "8px 10px",
                                  borderRadius: 10,
                                  border: "1px solid var(--line)",
                                  background: fromHr ? "var(--accent-soft)" : "var(--surface-muted)",
                                }}
                              >
                                <div className="small" style={{ fontWeight: 620 }}>
                                  {fromHr
                                    ? t("complaint_author_hr")
                                    : t("complaint_author_employee")}
                                </div>
                                <div className="small" style={{ whiteSpace: "pre-wrap", marginTop: 2 }}>
                                  {message.body}
                                </div>
                                <div className="small faint" style={{ marginTop: 4 }}>
                                  {formatDateTime(message.created_at)}
                                </div>
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>

                  {closed ? (
                    <div className="small muted">{t("complaints_closed_note")}</div>
                  ) : (
                    <form onSubmit={submitReply} className="grid" style={{ gap: 8 }}>
                      <Field label={t("complaints_reply_label")}>
                        <textarea
                          value={replyBody}
                          onChange={(event) => setReplyBody(event.target.value)}
                          rows={3}
                          maxLength={2000}
                          disabled={readOnly}
                        />
                      </Field>
                      <Field
                        label={t("complaints_status_change")}
                        hint={t("complaints_status_change_hint")}
                      >
                        <select
                          value={replyStatus}
                          onChange={(event) => setReplyStatus(event.target.value)}
                          disabled={readOnly}
                        >
                          <option value="">{t("complaints_status_keep")}</option>
                          <option value="open">{t("complaint_status_open")}</option>
                          <option value="in_review">{t("complaint_status_in_review")}</option>
                          <option value="resolved">{t("complaint_status_resolved")}</option>
                          <option value="rejected">{t("complaint_status_rejected")}</option>
                        </select>
                      </Field>
                      {replyError ? <ErrorBox>{replyError}</ErrorBox> : null}
                      <div>
                        <button
                          className="btn primary"
                          type="submit"
                          disabled={readOnly || replyBusy || (!replyBody.trim() && !replyStatus)}
                        >
                          {replyBusy ? t("common_saving") : t("complaints_send_reply")}
                        </button>
                      </div>
                    </form>
                  )}
                </div>
              ) : null}
            </QueryState>
          )}
        </section>
      </div>
    </>
  );
}
