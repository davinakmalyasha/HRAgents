import { useT, type StringKey } from "./i18n";

const STATUS_KEYS: Record<string, StringKey> = {
  active: "status_active",
  imported: "status_imported",
  screening: "status_screening",
  review: "status_review",
  interview: "status_interview",
  offer: "status_offer",
  hired: "status_hired",
  withdrawn: "status_withdrawn",
  probation: "status_probation",
  notice: "status_notice",
  exited: "status_exited",
  pending: "status_pending",
  approved: "status_approved",
  rejected: "status_rejected",
  completed: "status_completed",
  complete: "status_completed",
  cancelled: "status_cancelled",
  canceled: "status_cancelled",
  superseded: "status_superseded",
  draft: "status_draft",
  computed: "status_computed",
  sent: "status_sent",
  accepted: "status_accepted",
  declined: "status_declined",
  expired: "status_expired",
  verified: "status_verified",
  unverified: "status_unverified",
  open: "status_open",
  closed: "status_closed",
  contained: "status_contained",
  notified: "status_notified",
  done: "status_done",
  skipped: "status_skipped",
  in_progress: "status_in_progress",
  summarized: "status_summarized",
  activated: "status_activated",
  queued: "status_queued",
  read: "status_read",
  dismissed: "status_dismissed",
  terminated: "status_terminated",
  ok: "status_ok",
  missing: "status_missing",
  file_only: "status_file_only",
  keychain_only: "status_keychain_only",
  mismatch: "status_mismatch",
  invalid_mac: "status_invalid_mac",
  truncated: "status_truncated",
  diverged: "status_diverged",
  unavailable: "status_unavailable",
  urgent: "status_urgent",
  warning: "status_warning",
  info: "status_info",
  monthly: "status_monthly",
  thr: "status_thr",
  final: "status_final",
  adjustment: "status_adjustment",
};

export function useStatusLabel(): (status: string | null | undefined) => string {
  const t = useT();
  return (status) => {
    if (!status) return "—";
    const key = STATUS_KEYS[status];
    return key ? t(key) : status.replaceAll("_", " ");
  };
}
