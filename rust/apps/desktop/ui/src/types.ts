export type Role = "hr_operator" | "hr_admin" | "payroll_preparer" | "payroll_approver" | "read_only_auditor";

export interface Page<T> {
  items: T[];
  total: number;
  limit: number;
  offset: number;
}
export type Money = number; // integer sen; format from sen (never a rupiah float)

export interface AppInfo {
  name: string;
  version: string;
  company: string | null;
  setup_required: boolean;
  role: Role | null;
  recovery_required: boolean;
  restore_interrupted: string | null;
}

export interface SessionView {
  operator_id: string;
  display_name: string;
  role: Role;
  started_at: string;
  last_activity_at: string;
  locked: boolean;
  reauth_fresh: boolean;
}

export type EmploymentStatus = "active" | "probation" | "notice" | "exited";

export interface Employee {
  id: string;
  employee_no: string;
  full_name: string;
  preferred_name: string | null;
  email: string | null;
  phone: string | null;
  job_title: string;
  org_unit: string;
  manager_id: string | null;
  shift_id?: string | null;
  status: EmploymentStatus;
  hire_date: string;
  end_date: string | null;
  birth_date: string | null;
  ptkp_status: string | null;
  dependents: number;
  jkk_risk_class: number | null;
  npwp: string | null;
  bank_name: string | null;
  bank_account: string | null;
  bpjs_kesehatan_no: string | null;
  bpjs_ketenagakerjaan_no: string | null;
  created_at: string;
  updated_at: string;
  version: number;
}

export interface Compensation {
  id: string;
  employee_id: string;
  effective_from: string;
  base_salary: number;
  fixed_allowances: number;
  variable_allowances: number;
  currency: string;
  created_at: string;
  created_by: string;
}

export type ContractKind = "permanent" | "fixed_term" | "probation" | "intern";
export type ContractStatus = "draft" | "active" | "expired" | "terminated";

export interface Contract {
  id: string;
  employee_id: string;
  kind: ContractKind;
  start_date: string;
  end_date: string | null;
  status: ContractStatus;
  document_id: string | null;
  created_at: string;
}

export interface OnboardingStep {
  key: string;
  title: string;
  category: string;
  required: boolean;
  status: "pending" | "in_progress" | "done" | "skipped";
  due_date: string | null;
  completed_at: string | null;
  completed_by: string | null;
  document_request_id: string | null;
  notes: string | null;
}

export interface OnboardingPlan {
  id: string;
  employee_id: string;
  template_name: string;
  status: "draft" | "in_progress" | "completed" | "cancelled";
  steps: OnboardingStep[];
  created_at: string;
  completed_at: string | null;
}

export interface Job {
  id: string;
  title: string;
  org_unit: string;
  location: string;
  employment_type: string;
  status: "draft" | "open" | "paused" | "closed";
  openings: number;
  rubric_id: string | null;
  created_at: string;
  description?: string | null;
  requisition_no?: string | null;
  requested_by?: string | null;
  justification?: string | null;
  approved_by?: string | null;
  approved_at?: string | null;
  posting_channels: string[];
  fad_required_majors: string[];
  fad_min_gpa_centi?: number | null;
  fad_min_experience_months?: number | null;
  fad_min_accreditation?: string | null;
  expires_on?: string | null;
}

export type ConsentStatus = "pending" | "granted" | "withdrawn" | "expired";

export interface Candidate {
  id: string;
  full_name: string;
  email: string | null;
  phone: string | null;
  source: string;
  headline: string | null;
  location: string | null;
  major?: string | null;
  university?: string | null;
  accreditation?: string | null;
  gpa_centi?: number | null;
  experience_months?: number | null;
  address?: string | null;
  consent: ConsentStatus;
  document_ids: string[];
  created_at: string;
}

export type ApplicationStage =
  | "imported"
  | "screening"
  | "review"
  | "interview"
  | "offer"
  | "hired"
  | "rejected"
  | "withdrawn";

export interface Application {
  id: string;
  candidate_id: string;
  job_id: string;
  stage: ApplicationStage;
  priority: number;
  created_at: string;
  updated_at: string;
  rejection_reason: string | null;
  rejected_by: string | null;
  talent_pool: boolean;
  candidate_name?: string | null;
}

export interface FadCheck {
  key: string;
  label: string;
  passed: boolean;
  detail: string;
}

export interface FadReport {
  checks: FadCheck[];
  eligible: boolean;
  complete: boolean;
  configured: boolean;
}

export interface DckField {
  key: string;
  label: string;
  present: boolean;
}

export interface DckReport {
  fields: DckField[];
  complete: boolean;
}

export interface CandidatePacketExport {
  filename: string;
  base64: string;
  file_count: number;
}

export interface Assessment {
  id: string;
  application_id: string;
  kind: "psikotes" | "final_review";
  source: string;
  external_ref?: string | null;
  dominant_bucket?: string | null;
  aptitude_bp?: number | null;
  passed_standard?: boolean | null;
  override_passed: boolean;
  override_reason?: string | null;
  payload_json?: string | null;
  note?: string | null;
  recorded_by?: string | null;
  created_at: string;
}

export interface RecommendationView {
  band: "recommend" | "consider" | "not_recommend";
  combined_bp?: number | null;
  reasons: string[];
  fad_eligible: boolean;
  assessment_blocked: boolean;
  evaluation_bp?: number | null;
  interview_weighted_centi?: number | null;
}

export interface JobRequisitionInput {
  title: string;
  org_unit: string;
  location: string;
  employment_type: string;
  openings: number;
  description?: string | null;
  requisition_no?: string | null;
  requested_by?: string | null;
  justification?: string | null;
  posting_channels: string[];
  fad_required_majors: string[];
  fad_min_gpa_centi?: number | null;
  fad_min_experience_months?: number | null;
  fad_min_accreditation?: string | null;
  expires_on?: string | null;
}

export interface RecordAssessmentInput {
  application_id: string;
  kind: string;
  source: string;
  external_ref?: string | null;
  dominant_bucket?: string | null;
  aptitude_bp?: number | null;
  passed_standard?: boolean | null;
  note?: string | null;
}

export interface FinalReviewInput {
  application_id: string;
  documents_verified: boolean;
  evaluation_reviewed: boolean;
  user_approved: boolean;
  note?: string | null;
}

export interface WebImportOutcome {
  imported: number;
  skipped: number;
  assessments: number;
  application_ids: string[];
}

export interface Dimension {
  key: string;
  label: string;
  weight_bp: number;
}

export interface Rubric {
  id: string;
  name: string;
  dimensions: Dimension[];
  merit_floor_bp: number;
  sigma_limit_bp: number;
}

export interface Evidence {
  dimension: string;
  quote: string;
  source_document_id: string;
  confidence_bp: number;
  page: number | null;
}

export interface Evaluation {
  id: string;
  application_id: string;
  rubric_id: string;
  dimension_scores: Record<string, number>;
  overall_bp: number;
  sigma_bp: number;
  runs: number;
  evidence: Evidence[];
  flags: string[];
  created_at: string;
}

export type PolicyOutcome =
  | "HumanReview"
  | { GatedRejection: { requires_signoff: boolean } }
  | { Blocked: { code: string; message: string } };

export interface EvaluationView {
  evaluation: Evaluation;
  policy: PolicyOutcome;
  candidate_name: string;
}

export type ApprovalKind =
  | "rejection_override"
  | "payroll_sign_off"
  | "offer_approval"
  | "erasure"
  | "leave"
  | "document"
  | "job_requisition"
  | "user_interview";

export interface ApprovalRequest {
  id: string;
  kind: ApprovalKind;
  title: string;
  summary: string;
  subject_type: string;
  subject_id: string;
  status: "open" | "approved" | "rejected" | "expired" | "cancelled";
  priority: "low" | "normal" | "high" | "urgent";
  due_on: string | null;
  requested_by: string | null;
  created_at: string;
  decided_by: string | null;
  decided_at: string | null;
  decision_note: string | null;
}

export interface AuditPageView {
  entries: AuditEntry[];
  total: number;
  limit: number;
  offset: number;
}

export interface AuditEntry {
  seq: number;
  entry_id: string;
  created_at: string;
  actor: {
    actor_type: "system" | "agent" | "human";
    actor_id: string;
    display_name: string | null;
    provenance: "authenticated" | "system_job" | "agent_tool" | "legacy_string";
    role: string | null;
  };
  action: string;
  subject_type: string;
  subject_id: string;
  payload: unknown;
  prev_hash: string | null;
  entry_hash: string;
}

export interface AuditVerification {
  entries: number;
  head_hash: string | null;
}

export type ReminderSeverity = "urgent" | "warning" | "info";

export interface Reminder {
  kind: string;
  title: string;
  detail: string;
  code: string;
  params: Record<string, string>;
  due_on: string | null;
  severity: ReminderSeverity;
  subject_type: string;
  subject_id: string;
}

export interface TodayView {
  approvals: ApprovalRequest[];
  open_onboarding: string[];
  expiring_documents: Document[];
  recent_audit: AuditEntry[];
  headcount: number;
}

export interface LeaveType {
  id: string;
  name: string;
  annual_quota_x2: number;
  carry_over_max_x2: number;
  requires_attachment: boolean;
  active: boolean;
  paid?: boolean;
}

export interface LeaveBalance {
  employee_id: string;
  leave_type_id: string;
  year: number;
  entitled_x2: number;
  adjustment_x2: number;
  used_x2: number;
  pending_x2: number;
}

export interface LeaveRequest {
  id: string;
  employee_id: string;
  leave_type_id: string;
  start_date: string;
  end_date: string;
  days_x2: number;
  half_day_start: boolean;
  half_day_end: boolean;
  reason: string;
  status: "pending" | "approved" | "rejected" | "cancelled";
  recorded_by: string;
  decided_by: string | null;
  decided_at: string | null;
  decision_note: string | null;
  attachment_document_id: string | null;
  created_at: string;
}

export interface LeaveView {
  request: LeaveRequest;
  balance: LeaveBalance;
}

export interface PayrollAnomaly {
  code: string;
  severity: "info" | "warning" | "error";
  employee_id: string | null;
  detail: string;
}

export interface PayrollLine {
  employee_id: string;
  employee_name: string;
  base_salary: Money;
  allowances: Money;
  overtime_pay: Money;
  bonus: Money;
  additional_allowance: Money;
  gross: Money;
  bpjs_kesehatan_employee: Money;
  bpjs_jht_employee: Money;
  bpjs_jp_employee: Money;
  pph21: Money;
  other_deductions: Money;
  loan_deduction: Money;
  total_deductions: Money;
  net: Money;
  bpjs_kesehatan_employer: Money;
  bpjs_jht_employer: Money;
  bpjs_jp_employer: Money;
  bpjs_jkk_employer: Money;
  bpjs_jkm_employer: Money;
  employer_cost: Money;
  thr_months_bp: number | null;
  severance_pay: Money;
  leave_payout: Money;
  notes: string[];
}

export interface PayrollTotals {
  employees: number;
  gross: Money;
  net: Money;
  employee_deductions: Money;
  employer_cost: Money;
  pph21: Money;
}

export interface PayslipItem {
  label: string;
  amount: Money;
}

export interface PayslipView {
  run_id: string;
  kind: "monthly" | "thr" | "final" | "adjustment";
  period: string;
  status: "draft" | "computed" | "approved" | "cancelled" | "superseded";
  company: string | null;
  employee_name: string;
  employee_no: string | null;
  job_title: string | null;
  earnings: PayslipItem[];
  deductions: PayslipItem[];
  employer_contributions: PayslipItem[];
  gross: Money;
  total_deductions: Money;
  net: Money;
  employer_cost: Money;
  notes: string[];
}

export interface PayrollRun {
  id: string;
  kind: "monthly" | "thr" | "final" | "adjustment";
  period: string;
  status: "draft" | "computed" | "approved" | "cancelled" | "superseded";
  lines: PayrollLine[];
  anomalies: PayrollAnomaly[];
  totals: PayrollTotals;
  rate_table_ids: string[];
  operator_inputs: PayrollOperatorInput[];
  created_at: string;
  computed_at: string | null;
  approved_at: string | null;
  approved_by: string | null;
  computed_by: string | null;
  supersede_reason: string | null;
}

export interface PayrollView {
  run: PayrollRun;
  blocking: number;
}

export interface SearchView {
  hits: SearchHit[];
  truncated: boolean;
}

export interface SearchHit {
  kind: string;
  id: string;
  title: string;
  subtitle: string;
  parent_kind?: string | null;
  parent_id?: string | null;
}

export interface OperatorView {
  id: string;
  username: string;
  display_name: string;
  role: Role;
  active: boolean;
  created_at: string;
}

export interface RateEntry {
  key: string | null;
  employee_share_bp: number;
  employer_share_bp: number;
  wage_cap: number | null;
  flat_amount: number | null;
  multiplier_bp: number | null;
  lower_bound: number | null;
  upper_bound: number | null;
  hours_per_month: number | null;
  note: string | null;
}

export interface RateTable {
  id: string;
  kind: string;
  effective_from: string;
  effective_to: string | null;
  verified: boolean;
  verified_by: string | null;
  verified_at: string | null;
  source_note: string | null;
  entries: RateEntry[];
}

export interface PayrollInput {
  employee_id: string;
  employee_name: string;
  base_salary: Money;
  fixed_allowances: Money;
  variable_allowances: Money;
  additional_allowance: Money;
  overtime_minutes: number;
  absence_days: number;
  absence_half_days?: number;
  working_days: number;
  bonus: Money;
  other_deductions: Money;
  loan_deduction: Money;
  service_months: number;
  thr_absence_proration?: boolean;
  severance_pay: Money;
  unused_leave_days_x2: number;
  leave_payout_per_day: Money;
  leave_payout_divisor_days: number;
  thr_pph21_withhold: boolean;
  note: string | null;
}

export interface PayrollPreviewLine {
  input: PayrollInput;
  employee_no: string;
  job_title: string;
  working_days: number;
  eligible_workdays: number;
  non_employed_workdays: number;
  present_days: number;
  paid_leave_x2: number;
  unpaid_leave_x2: number;
  missing_checkin_x2: number;
  proposed_absence_x2: number;
  proposed_overtime_minutes: number;
  unused_leave_x2: number;
  leave_payout_per_day: Money;
  active_loan_id: string | null;
  loan_outstanding: Money;
  suggested_severance: Money;
  requires_confirmation: boolean;
  anomalies: string[];
}

export interface PayrollPreviewIncomplete {
  employee_id: string;
  employee_no: string;
  full_name: string;
  reasons: string[];
}

export interface PayrollPreview {
  period: string;
  kind: "monthly" | "thr" | "final" | "adjustment";
  lines: PayrollPreviewLine[];
  incomplete: PayrollPreviewIncomplete[];
  blocking: number;
  requires_confirmation: boolean;
  thr_policy: "no_absence_proration" | "prorate_by_absence";
  thr_policy_confirmed: boolean;
  thr_pph21_withhold: boolean;
  thr_pph21_confirmed: boolean;
  review_ready: boolean;
  reviews: StatutoryReviewStatus[];
}

export interface PayrollOperatorInput {
  employee_id: string | null;
  bonus: Money;
  additional_allowance: Money;
  other_deductions: Money;
  loan_deduction: Money;
  loan_id: string | null;
  severance_pay: Money;
  unused_leave_days_x2: number;
  leave_payout_per_day: Money;
  note: string | null;
}

export interface PayrollDecision {
  employee_id: string;
  deduct_missing_checkin_x2: number;
  approved_overtime_minutes: number;
  bonus: number;
  additional_allowance: number;
  other_deductions: number;
  loan_deduction: number;
  loan_id: string | null;
  severance_pay: number;
  unused_leave_days_x2: number;
  leave_payout_per_day: number;
  leave_payout_divisor_days: number;
  note: string;
}

export interface PayrollRunSummary {
  id: string;
  kind: "monthly" | "thr" | "final" | "adjustment";
  period: string;
  status: "draft" | "computed" | "approved" | "cancelled" | "superseded";
  anomalies: PayrollRun["anomalies"];
  totals: PayrollRun["totals"];
  created_at: string;
  computed_at: string | null;
  approved_at: string | null;
  approved_by: string | null;
  supersede_reason: string | null;
}

export interface PayrollPeriodInfo {
  period: string;
  working_days: number;
  holidays: { date: string; name: string }[];
}

export interface ImportTableOutcome {
  table: string;
  rows: number;
  inserted: number;
  skipped: number;
  errors: string[];
}

export interface ImportOutcome {
  source_hash: string;
  committed: boolean;
  tables: ImportTableOutcome[];
  skipped_tables: { table: string; rows: number }[];
  managers_linked: number;
  managers_unresolved: number;
  drafts_skipped: number;
  non_final_skipped: number;
  already_imported: boolean;
}

export interface ProviderCheckView {
  ok: boolean;
  code: string;
  message: string;
  latency_ms: number;
  checked_at: string;
}


export interface ReviewQuestion {
  key: string;
  prompt: string;
  kind: "rating" | "text" | "yes_no";
  required: boolean;
}

export interface ReviewForm {
  questions: ReviewQuestion[];
}

export interface ReviewCycle {
  id: string;
  name: string;
  status: "draft" | "active" | "closed";
  starts_on: string;
  ends_on: string;
  created_at: string;
}

export interface ReviewAnswer {
  rating: number | null;
  text: string | null;
  yes_no: boolean | null;
}

export interface ReviewAssignment {
  id: string;
  cycle_id: string;
  employee_id: string;
  reviewer_name: string;
  reviewer_email: string | null;
  status: "pending" | "sent" | "submitted" | "summarized";
  form: ReviewForm;
  response: Record<string, ReviewAnswer> | null;
  created_at: string;
  sent_at: string | null;
  submitted_at: string | null;
}

export interface Goal {
  id: string;
  employee_id: string;
  title: string;
  status: "draft" | "active" | "completed" | "cancelled";
  due_on: string | null;
  progress_bp: number;
  created_at: string;
}

export interface OffboardingStep {
  key: string;
  title: string;
  owner: string;
  required: boolean;
  status: "pending" | "in_progress" | "done" | "skipped";
  completed_at: string | null;
  completed_by: string | null;
  notes: string | null;
}

export interface OffboardingPlan {
  id: string;
  employee_id: string;
  last_day: string;
  status: "draft" | "in_progress" | "completed" | "cancelled";
  steps: OffboardingStep[];
  final_pay_run_id: string | null;
  created_at: string;
  completed_at: string | null;
}

export interface DocumentRequest {
  id: string;
  employee_id: string;
  document_type: string;
  status: "requested" | "uploaded" | "verified" | "rejected" | "cancelled";
  requested_at: string;
  due_on: string | null;
  document_id: string | null;
  note: string | null;
}

export type DocumentOwnerType = "employee" | "candidate" | "company" | "payroll_run";

export interface Document {
  id: string;
  owner_type: DocumentOwnerType;
  owner_id: string;
  filename: string;
  mime_type: string;
  sha256: string;
  size_bytes: number;
  status: "pending" | "verified" | "rejected" | "expired";
  expires_on: string | null;
  uploaded_at: string;
  verified_at: string | null;
  verified_by: string | null;
  rejection_reason: string | null;
  tags: string[];
}

export interface DocumentBytes {
  document: Document;
  base64: string;
  size_bytes: number;
}

export type SlotMode = "onsite" | "remote" | "phone";

export interface InterviewSlot {
  starts_at: string;
  duration_minutes: number;
  mode: SlotMode;
  location: string | null;
}

export type InterviewStatus =
  | "scheduled"
  | "in_progress"
  | "awaiting_ratings"
  | "submitted"
  | "debrief_confirmed";

export interface InterviewQuestion {
  key: string;
  dimension_key: string;
  question: string;
  basis_quote?: string | null;
}

export interface TranscriptEvidence {
  dimension_key: string;
  span_index: number;
  quote: string;
  ai_extracted: boolean;
}

export interface ScorecardRating {
  dimension_key: string;
  rating: number;
  rationale: string;
  evidence: TranscriptEvidence[];
}

export type ScorecardStatus = "draft" | "submitted" | "superseded";

export interface InterviewScorecard {
  id: string;
  session_id: string;
  operator_id: string;
  status: ScorecardStatus;
  ratings: ScorecardRating[];
  created_at: string;
  submitted_at: string | null;
}

export interface InterviewSession {
  id: string;
  application_id: string;
  schedule_proposal_id: string | null;
  rubric_json: string;
  status: InterviewStatus;
  transcript_document_id: string | null;
  transcript_sha256: string | null;
  guide_json: string;
  evidence_json: string;
  summary_ai: string | null;
  summary_final: string | null;
  summary_confirmed_by: string | null;
  summary_confirmed_at: string | null;
  created_by: string;
  created_at: string;
}

export interface InterviewAggregate {
  session_id: string;
  submitted_scorecards: number;
  dimension_mean_centi: Record<string, number>;
  weighted_average_centi: number | null;
  flags: string[];
  computed_at: string;
}

export interface InterviewView {
  session: InterviewSession;
  scorecards: InterviewScorecard[];
  aggregate: InterviewAggregate;
}

export type ProposalStatus = "proposed" | "confirmed" | "declined" | "expired";

export interface ScheduleProposal {
  id: string;
  application_id: string;
  slots: InterviewSlot[];
  status: ProposalStatus;
  confirmed_index: number | null;
  created_at: string;
  decided_at: string | null;
}

export type OfferStatus = "draft" | "approved" | "sent" | "accepted" | "declined" | "expired";

export interface AttendanceCsvOutcome {
  imported: number;
  skipped: number;
  errors: string[];
}

export interface EmployeeCsvOutcome {
  imported: number;
  errors: string[];
}

export interface CompanyProfileView {
  legal_name: string;
  npwp: string | null;
  address: string | null;
}

export interface Offer {
  id: string;
  application_id: string;
  position_title: string;
  salary_sen: number | null;
  start_date: string | null;
  expires_on: string | null;
  status: OfferStatus;
  note: string | null;
  letter_document_id: string | null;
  signature_name: string | null;
  signature_hash: string | null;
  signed_at: string | null;
  created_at: string;
  decided_at: string | null;
}

export type MessageKind = "rejection" | "offer" | "interview" | "update";
export type MessageChannel = "email" | "whatsapp" | "phone" | "note";
export type MessageStatus = "draft" | "queued" | "sent" | "cancelled";
export type MessageDirection = "outbound" | "inbound";

export interface CandidateMessage {
  id: string;
  candidate_id: string;
  application_id: string | null;
  kind: MessageKind;
  channel: MessageChannel;
  subject: string | null;
  body: string;
  status: MessageStatus;
  direction: MessageDirection;
  created_at: string;
  sent_at: string | null;
}

export interface MessageTemplate {
  id: string;
  name: string;
  kind: MessageKind;
  channel: MessageChannel;
  subject: string | null;
  body: string;
  created_at: string;
  updated_at: string;
}

export interface FeedbackReport {
  id: string;
  application_id: string;
  candidate_name: string;
  job_title: string;
  summary: string;
  strengths: string[];
  growth_areas: string[];
  created_at: string;
}

export type RetentionAction = "purge" | "anonymize" | "archive";

export interface RetentionPolicy {
  id: string;
  record_type: string;
  retention_months: number;
  action: RetentionAction;
  legal_basis: string;
  active: boolean;
}

export interface RetentionHold {
  id: string;
  subject_type: "candidate" | "employee";
  subject_id: string;
  reason: string;
  until: string | null;
  created_by: string;
  created_at: string;
}

export interface RetentionDueItem {
  record_type: string;
  subject_type: string;
  subject_id: string;
  subject_name: string;
  record_created: string;
  due_on: string;
  action: string;
  blocked_by_hold: boolean;
}

export interface EmployeeArchiveRecord {
  id: string;
  employee_id: string;
  archive_name: string;
  archive_sha256: string;
  format_version: string;
  created_at: string;
  operator_id: string;
}

export interface EmployeeRetentionPreview {
  employee_id: string;
  employee_no: string;
  employee_name: string;
  end_date: string | null;
  eligible: boolean;
  block_reasons: string[];
  documents: number;
  payroll_runs: number;
  audit_entries: number;
  residual_pii: string[];
}

export interface AnonymizeEmployeeInput {
  employee_id: string;
  confirmation: string;
  reason: string;
}

export interface ArchiveEmployeeInput {
  employee_id: string;
  path: string;
  passphrase: string;
  passphrase_confirmation: string;
  confirmation: string;
  reason: string;
}

export interface EmployeeRetentionResult {
  employee: Employee;
  archive: EmployeeArchiveRecord | null;
  documents_queued: number;
  residual_pii: string[];
}

export interface EmployeeArchiveVerification {
  employee_id: string;
  employee_name: string;
  created_at: string;
  documents: number;
  payroll_runs: number;
  audit_entries: number;
  manifest_hash: string;
}

export type ErasureStatus = "pending" | "approved" | "rejected" | "completed" | "cancelled";

export interface ErasureRequest {
  id: string;
  subject_type: "candidate" | "employee";
  subject_id: string;
  reason: string;
  status: ErasureStatus;
  requested_at: string;
  decided_by: string | null;
  decided_at: string | null;
  executed_at: string | null;
  retained: string[];
}

export type BreachSeverity = "low" | "medium" | "high" | "critical";
export type BreachStatus = "open" | "contained" | "notified" | "closed";

export interface BreachIncident {
  id: string;
  title: string;
  description: string;
  severity: BreachSeverity;
  status: BreachStatus;
  discovered_at: string;
  contained_at: string | null;
  notified_at: string | null;
  steps: string[];
  owner: string;
}

export interface ConsentRecord {
  id: string;
  subject_type: "candidate" | "employee";
  subject_id: string;
  purpose: string;
  state: "pending" | "granted" | "withdrawn" | "expired";
  source: string;
  granted_at: string | null;
  withdrawn_at: string | null;
  expires_on: string | null;
  note: string | null;
}

export interface PolicyDocument {
  slug: string;
  title: string;
  body: string;
  effective_from: string | null;
  owner: string | null;
}

export interface ProviderConfig {
  provider: string;
  base_url: string | null;
  model: string;
  api_key_env: string;
}

export interface RankedApplication {
  application_id: string;
  candidate_name: string;
  stage: string;
  overall_bp: number | null;
  sigma_bp: number | null;
  flags: string[];
  has_evaluation: boolean;
}

export type ReviewSubjectKind = "rate_table" | "policy" | "payroll_run" | "annual_report";
export type ReviewScope = "rate_table" | "thr_policy" | "final_settlement" | "annual_pph21";

export interface StatutoryReview {
  id: string;
  subject_kind: ReviewSubjectKind;
  subject_id: string;
  content_hash: string;
  reviewer_name: string;
  reviewer_firm: string | null;
  reviewer_reference: string;
  reviewed_on: string;
  scope: ReviewScope;
  note: string | null;
  created_at: string;
  operator_id: string;
}

export interface StatutoryReviewStatus {
  subject_kind: ReviewSubjectKind;
  subject_id: string;
  label: string;
  content_hash: string;
  verified: boolean | null;
  reviewed: boolean;
  reviewer_name: string | null;
  reviewed_on: string | null;
  detail: string | null;
}

export interface RecordStatutoryReviewInput {
  subject_kind: ReviewSubjectKind;
  subject_id: string;
  scope: ReviewScope;
  reviewer_name: string;
  reviewer_firm: string | null;
  reviewer_reference: string;
  reviewed_on: string;
  note: string | null;
}

export interface StatutoryPacketExport {
  xlsx_path: string;
  json_path: string;
  packet_hash: string;
  xlsx_bytes: number;
  json_bytes: number;
}

export interface AnnualReportExport {
  path: string;
  report_hash: string;
  bytes: number;
}

export interface PayrollReadiness {
  run_id: string;
  blocking: number;
  warnings: number;
  lines: number;
  ready: boolean;
  sentences: string[];
  reviews: StatutoryReviewStatus[];
}

export interface AttendanceFinding {
  kind: string;
  date: string | null;
  detail: string;
}

export interface Shift {
  id: string;
  name: string;
  start_minute: number;
  end_minute: number;
  grace_minutes: number;
  workdays_mask: number;
}

export interface Checkin {
  id: string;
  employee_id: string;
  date: string;
  in_minute: number;
  out_minute: number;
  source: "manual" | "import";
  note: string | null;
  created_at: string;
}

export interface AttendanceSummary {
  employee_id: string;
  year: number;
  month: number;
  workdays: number;
  present_days: number;
  absent_days: number;
  late_minutes: number;
  overtime_minutes: number;
  worked_minutes: number;
}

export interface DocumentHealth {
  expiring: string[];
  overdue_requests: string[];
}

export interface BriefingItem {
  code: string;
  params: Record<string, string>;
  text: string;
}

export interface DailyBriefing {
  sentences: string[];
  items: BriefingItem[];
}

export interface PolicyHit {
  slug: string;
  title: string;
  excerpt: string;
  score: number;
}

export interface AskResponse {
  body: string;
  citations: PolicyHit[];
  matched: boolean;
  provider_used: boolean;
}

export interface PersistedAskProposal {
  id: string;
  status: string;
  resolution: string | null;
  kind: string;
  title: string;
  summary: string;
  payload: Record<string, unknown>;
  missing: string[];
  requires_reauth: boolean;
}

export interface AskTurn {
  question: string;
  answer: string;
  citations: PolicyHit[];
  asked_at: string;
  answered_at: string;
  proposal?: PersistedAskProposal | null;
}

export interface AgentProposalView {
  kind: string;
  title: string;
  summary: string;
  payload: Record<string, unknown>;
  missing: string[];
  requires_reauth?: boolean;
  /** Persisted proposal id (survives restart; null for in-flight turns). */
  proposal_id?: string | null;
}

export type AgentResult =
  | { type: "reply"; body: string; citations: PolicyHit[] }
  | { type: "proposal"; proposal: AgentProposalView };

export interface ProviderConfigView {
  provider: string;
  base_url: string | null;
  model: string;
  api_key_env: string;
  updated_at: string;
  updated_by: string;
  has_key?: boolean;
}

export interface ProviderPreset {
  id: string;
  label: string;
  description: string;
  provider: string;
  base_url: string | null;
  default_model: string;
  fallback_models: string[];
  key_hint: string;
}

export interface SetProviderRequest {
  provider: string;
  model: string;
  base_url: string | null;
  api_key: string | null;
  consent: boolean;
}

export type LoanStatus = "active" | "closed";

export interface EmployeeLoan {
  id: string;
  employee_id: string;
  principal: Money;
  monthly_installment: Money;
  outstanding: Money;
  start_date: string;
  status: LoanStatus;
  note: string | null;
  created_at: string;
  updated_at: string;
}

export interface LeaveCalendarEntry {
  request_id: string;
  employee_id: string;
  employee_name: string;
  leave_type: string;
  paid: boolean;
  status: "pending" | "approved" | "rejected" | "cancelled";
  half_day: boolean;
}

export interface LeaveCalendarDay {
  date: string;
  working_day: boolean;
  holiday: string | null;
  approved: LeaveCalendarEntry[];
  pending: LeaveCalendarEntry[];
}

export interface LeaveCalendar {
  year: number;
  month: number;
  days: LeaveCalendarDay[];
  approved_requests: number;
  pending_requests: number;
  approved_days_x2: number;
  pending_days_x2: number;
}

export interface Notification {
  id: string;
  dedupe_key: string;
  kind: string;
  title: string;
  detail: string;
  code: string;
  params: Record<string, string>;
  due_on: string | null;
  severity: "urgent" | "warning" | "info";
  subject_type: string;
  subject_id: string;
  created_at: string;
  read_at: string | null;
  dismissed_at: string | null;
}

export interface AnnualTaxLine {
  employee_id: string;
  employee_name: string;
  gross: Money;
  employee_jht: Money;
  employee_jp: Money;
  occupational_allowance: Money;
  ptkp: Money;
  taxable: Money;
  tax_due: Money;
  withheld: Money;
  over_withheld: Money;
}

export type AuditAnchorState =
  | "ok"
  | "missing"
  | "file_only"
  | "keychain_only"
  | "mismatch"
  | "invalid_mac"
  | "truncated"
  | "diverged"
  | "unavailable";

export interface AnchorSlotStatus {
  state: "present" | "absent" | "unsupported" | "error";
  detail: string;
}

export interface AuditAnchorStatus {
  state: AuditAnchorState;
  anchor_seq: number | null;
  live_seq: number;
  detail: string;
  file: AnchorSlotStatus;
  keychain: AnchorSlotStatus;
  repairable: boolean;
}

export interface DeadLetterEffectView {
  id: string;
  kind: string;
  attempts: number;
  last_error: string | null;
  created_at: string;
}

export interface EffectStatusView {
  pending: number;
  dead: DeadLetterEffectView[];
}

export interface AnnualTaxReconciliation {
  year: number;
  lines: AnnualTaxLine[];
  gross: Money;
  withheld: Money;
  tax_due: Money;
  over_withheld: Money;
}

export interface GeofenceLocation {
  id: string;
  name: string;
  latitude: number;
  longitude: number;
  radius_m: number;
}

export interface AttendancePortalConfig {
  enabled: boolean;
  port: number;
  locations: GeofenceLocation[];
}

export interface PortalServerStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  urls: string[];
  error: string | null;
}

export interface PortalPunch {
  id: string;
  employee_id: string;
  work_date: string;
  kind: "in" | "out";
  at: string;
  minute: number;
  latitude: number;
  longitude: number;
  accuracy_m: number | null;
  distance_m: number;
  location_id: string;
  location_name: string;
  radius_m: number;
  status: "pending" | "approved" | "rejected";
  review_note: string | null;
  reviewed_by: string | null;
  reviewed_at: string | null;
  created_at: string;
}

export type PortalPunchView = PortalPunch & {
  employee_no: string;
  employee_name: string;
};

export interface PortalCredentialView {
  employee_id: string;
  employee_no: string;
  full_name: string;
  active: boolean;
  locked: boolean;
  last_login_at: string | null;
  created_at: string;
}

export interface PortalPinIssued {
  employee_id: string;
  employee_no: string;
  full_name: string;
  pin: string;
}

export interface ComplaintView {
  id: string;
  anonymous: boolean;
  category: string;
  title: string;
  body: string;
  status: "open" | "in_review" | "resolved" | "rejected";
  created_at: string;
  updated_at: string;
  employee_name: string;
  employee_no: string | null;
  message_count: number;
}

export interface ComplaintMessage {
  id: string;
  complaint_id: string;
  author: "employee" | "hr";
  operator_id?: string | null;
  body: string;
  created_at: string;
}

export interface ComplaintDetailView {
  complaint: ComplaintView;
  messages: ComplaintMessage[];
}

export interface ComplaintReplyInput {
  complaint_id: string;
  body?: string | null;
  status?: string | null;
}

export interface EmailTransportConfig {
  from_name: string;
  from_email: string;
  reply_to: string | null;
  enabled: boolean;
  automation_enabled: boolean;
}

export interface EmailConfigView {
  config: EmailTransportConfig;
  configured: boolean;
}

export interface EmailConfigInput {
  from_name: string;
  from_email: string;
  reply_to?: string | null;
  enabled: boolean;
  automation_enabled: boolean;
  api_key?: string | null;
  clear_key: boolean;
}

export interface EmailOutboxEntry {
  id: string;
  event: string;
  to_address: string;
  subject: string;
  body: string;
  status: "queued" | "sent" | "failed";
  provider: string;
  provider_id: string | null;
  error: string | null;
  attempts: number;
  created_at: string;
  sent_at: string | null;
}

export interface MessagingTransportConfig {
  provider: "twilio" | "meta";
  enabled: boolean;
  twilio_account_sid: string;
  twilio_sms_from: string;
  twilio_whatsapp_from: string;
  twilio_status_callback_url: string | null;
  meta_phone_number_id: string;
}

export interface MessagingConfigView {
  config: MessagingTransportConfig;
  twilio_configured: boolean;
  meta_configured: boolean;
}

export interface MessagingConfigInput {
  provider: "twilio" | "meta";
  enabled: boolean;
  twilio_account_sid: string;
  twilio_sms_from: string;
  twilio_whatsapp_from: string;
  twilio_status_callback_url?: string | null;
  meta_phone_number_id: string;
  twilio_auth_token?: string | null;
  meta_access_token?: string | null;
  clear_twilio_token: boolean;
  clear_meta_token: boolean;
}

export type MessagingChannel = "sms" | "whatsapp";

export type MessagingDeliveryStatus =
  | "queued"
  | "sending"
  | "sent"
  | "delivered"
  | "read"
  | "undelivered"
  | "failed"
  | "canceled";

export interface MessagingOutboxEntry {
  id: string;
  provider: string;
  channel: MessagingChannel;
  recipient_msisdn: string;
  sender_msisdn: string | null;
  purpose: string;
  template_id: string | null;
  body: string;
  status: MessagingDeliveryStatus;
  provider_message_id: string | null;
  error: string | null;
  error_code: string | null;
  attempts: number;
  candidate_id: string | null;
  application_id: string | null;
  employee_id: string | null;
  complaint_id: string | null;
  message_id: string | null;
  created_by: string;
  created_at: string;
  sent_at: string | null;
  updated_at: string;
}

export interface PsychProviderConfig {
  provider_id: string;
  min_aptitude_bp: number | null;
  required_scale_minimums: Record<string, number>;
}

export interface PsychProviderConfigView {
  config: PsychProviderConfig;
  secret_configured: boolean;
}

export interface PsychProviderConfigInput {
  provider_id: string;
  min_aptitude_bp?: number | null;
  required_scale_minimums: Record<string, number>;
  provider_secret?: string | null;
  clear_secret: boolean;
}

export interface CandidateInterviewQuestion {
  id: string;
  text: string;
  rubric_hint: string;
}

export interface CandidateInterviewInput {
  application_id: string;
  questions: CandidateInterviewQuestion[];
  valid_for_hours?: number;
}

export interface CandidateInterviewAnswerView {
  question_id: string;
  text: string;
}

export type CandidateInterviewState =
  | "draft"
  | "sent"
  | "opened"
  | "in_progress"
  | "submitted"
  | "reviewed";

export interface CandidateInterviewView {
  id: string;
  application_id: string;
  state: CandidateInterviewState;
  questions: CandidateInterviewQuestion[];
  consent_notice_version: string;
  approved_by: string;
  reviewed_by: string;
  sent_at: number | null;
  opened_at: number | null;
  expires_at: number | null;
  submitted_at: number | null;
  reviewed_at: number | null;
  answers: CandidateInterviewAnswerView[];
  expired: boolean;
}

export interface CandidateInterviewInviteView {
  session: CandidateInterviewView;
  invite_token: string;
  invite_path: string;
}

export interface JobBoardExportView {
  payload: string;
  format: string;
  source_tag: string;
  count: number;
  generated_at: string;
}

export interface DocumentReplaceInput {
  document_id: string;
  filename: string;
  mime_type: string;
  base64: string;
  expires_on?: string | null;
  tags: string[];
  reason: string;
}
