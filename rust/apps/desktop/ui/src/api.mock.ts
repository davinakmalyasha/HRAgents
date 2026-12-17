import type {
  AppInfo,
  Document,
  Application,
  ApprovalRequest,
  Assessment,
  JobRequisitionInput,
  AuditEntry,
  AuditVerification,
  Candidate,
  Employee,
  EmployeeArchiveRecord,
  EmployeeRetentionPreview,
  EmployeeRetentionResult,
  Evaluation,
  EvaluationView,
  Job,
  LeaveBalance,
  LeaveRequest,
  LeaveType,
  LeaveView,
  Checkin,
  CandidateMessage,
  Compensation,
  Contract,
  FeedbackReport,
  InterviewSlot,
  InterviewQuestion,
  InterviewScorecard,
  InterviewSession,
  InterviewView,
  ScorecardRating,
  MessageChannel,
  MessageKind,
  MessageTemplate,
  OffboardingPlan,
  Offer,
  OnboardingPlan,
  ScheduleProposal,
  ReviewAssignment,
  ReviewCycle,
  Goal,
  BreachIncident,
  ConsentRecord,
  DocumentRequest,
  ErasureRequest,
  Reminder,
  PolicyDocument,
  ProviderCheckView,
  ProviderConfigView,
  RetentionDueItem,
  RetentionHold,
  RetentionPolicy,
  PayrollRun,
  Rubric,
  SearchHit,
  AskTurn,
  PersistedAskProposal,
  SessionView,
  TodayView,
  EmployeeLoan,
  RateTable,
  Shift,
  AttendancePortalConfig,
  PortalServerStatus,
  PortalPunch,
  ComplaintReplyInput,
  ComplaintView,
  ComplaintDetailView,
  EmailConfigInput,
  EmailConfigView,
  EmailOutboxEntry,
  MessagingConfigView,
  MessagingOutboxEntry,
  PsychProviderConfigView,
  CandidateInterviewView,
  CandidateInterviewInviteView,
  JobBoardExportView,
} from "./types";

const mockContracts: Contract[] = [];
const mockCompensations: Compensation[] = [];
const mockBatchFiles = new Map<string, string[]>();
const mockReplacedDocumentIds = new Set<string>();
const mockDocumentBase64 = new Map<string, string>();

// Browser preview adapter. The packaged app always goes through Tauri IPC; this
// exists so every surface can be reviewed and tested without a webview
// runtime. It returns the same shapes and enforces the same gates.
// ---------------------------------------------------------------------------

const now = () => new Date().toISOString();
const uuid = () => crypto.randomUUID();
const idr = (rupiah: number) => rupiah * 100;

interface MockState {
  setupRequired: boolean;
  recoveryRequired: boolean;
  company: string;
  session: SessionView | null;
  employees: Employee[];
  onboarding: Record<string, OnboardingPlan>;
  jobs: Job[];
  jobRubrics: Record<string, Rubric>;
  policyDocs: PolicyDocument[];
  candidates: Candidate[];
  applications: Application[];
  evaluations: Evaluation[];
  approvals: ApprovalRequest[];
  audit: AuditEntry[];
  leaveTypes: LeaveType[];
  balances: LeaveBalance[];
  leaveRequests: LeaveRequest[];
  checkins: Checkin[];
  documents: Document[];
  payroll: PayrollRun[];
  ratesSeeded: boolean;
  thrPolicyReviewed: boolean;
  askTurns: AskTurn[];
  askProposals: PersistedAskProposal[];
  provider: ProviderConfigView | null;
  providerCheck: ProviderCheckView | null;
  reviewCycles: ReviewCycle[];
  reviewAssignments: ReviewAssignment[];
  goals: Goal[];
  offboarding: Record<string, OffboardingPlan>;
  documentRequests: DocumentRequest[];
  schedules: ScheduleProposal[];
  interviews: InterviewSession[];
  interviewScorecards: InterviewScorecard[];
  interviewTranscripts: Record<string, string>;
  offers: Offer[];
  messages: CandidateMessage[];
  messageTemplates: MessageTemplate[];
  feedback: FeedbackReport[];
  retentionPolicies: RetentionPolicy[];
  retentionHolds: RetentionHold[];
  erasureRequests: ErasureRequest[];
  breaches: BreachIncident[];
  loans: EmployeeLoan[];
  shifts: Shift[];
  rateTables: RateTable[];
  emailOutbox: EmailOutboxEntry[];
  messagingConfig: MessagingConfigView;
  messagingOutbox: MessagingOutboxEntry[];
  psychConfig: PsychProviderConfigView;
  candidateInterviews: CandidateInterviewView[];
}

const ayuId = uuid();
const budiId = uuid();
const jobId = uuid();
const candidateId = uuid();
const applicationId = uuid();
const leaveTypeId = uuid();
const payrollId = uuid();

function makeEmployee(
  id: string,
  no: string,
  name: string,
  title: string,
  unit: string,
  email: string,
): Employee {
  return {
    id,
    employee_no: no,
    full_name: name,
    preferred_name: null,
    email,
    phone: null,
    job_title: title,
    org_unit: unit,
    manager_id: null,
    shift_id: null,
    status: "active",
    hire_date: "2025-02-01",
    end_date: null,
    birth_date: null,
    ptkp_status: "TK/1",
    dependents: 1,
    jkk_risk_class: 1,
    npwp: null,
    bank_name: "BCA",
    bank_account: "1234567890",
    bpjs_kesehatan_no: null,
    bpjs_ketenagakerjaan_no: null,
    created_at: now(),
    updated_at: now(),
    version: 1,
  };
}

function makeAudit(seq: number, action: string, subject: string, title: string): AuditEntry {
  return {
    seq,
    entry_id: uuid(),
    created_at: now(),
    actor: {
      actor_type: "human",
      actor_id: "mock-operator",
      display_name: "Rina",
      provenance: "authenticated",
      role: "hr_operator",
    },
    action,
    subject_type: subject,
    subject_id: uuid(),
    payload: { title },
    prev_hash: seq === 0 ? null : "0".repeat(64),
    entry_hash: String(seq + 1).padStart(64, "a"),
  };
}

const forceRecovery =
  new URLSearchParams(window.location.search).has("recover");
const forceLogin =
  new URLSearchParams(window.location.search).has("login");

const state: MockState = {
  setupRequired: false,
  recoveryRequired: forceRecovery,
  company: "Nusantara Labs",
  session: forceLogin
    ? null
    : {
        operator_id: "mock-operator",
        display_name: "Rina",
        role: "hr_operator",
        started_at: now(),
        last_activity_at: now(),
        locked: false,
        reauth_fresh: true,
      },
  employees: [
    makeEmployee(ayuId, "E-001", "Ayu Lestari", "Backend Engineer", "Product", "ayu@example.com"),
    makeEmployee(budiId, "E-002", "Budi Santoso", "Product Designer", "Design", "budi@example.com"),
  ],
  onboarding: {},
  jobs: [
    {
      id: jobId,
      title: "Backend Engineer",
      org_unit: "Product",
      location: "Jakarta",
      employment_type: "full_time",
      status: "open",
      openings: 1,
      rubric_id: "backend-v1",
      created_at: now(),
      description: null,
      requisition_no: null,
      requested_by: null,
      justification: null,
      approved_by: null,
      approved_at: null,
      posting_channels: [],
      fad_required_majors: [],
      fad_min_gpa_centi: null,
      fad_min_experience_months: null,
      fad_min_accreditation: null,
    },
  ],
  jobRubrics: {
    [jobId]: {
      id: "backend-v1",
      name: "Backend Engineer",
      dimensions: [
        { key: "skills", label: "Technical skills", weight_bp: 6000 },
        { key: "impact", label: "Impact and ownership", weight_bp: 4000 },
      ],
      merit_floor_bp: 6000,
      sigma_limit_bp: 500,
    },
  },
  policyDocs: [
    {
      slug: "cuti-tahunan",
      title: "Cuti tahunan",
      body: "Karyawan mendapat 12 hari cuti tahunan. Sisa maksimal 3 hari dapat dibawa ke tahun berikut. HR mencatat cuti atas nama karyawan.",
      effective_from: null,
      owner: "HR",
    },
  ],
  candidates: [
    {
      id: candidateId,
      full_name: "Dimas Pratama",
      email: "dimas@example.com",
      phone: "+62 812 3456 7890",
      source: "LinkedIn",
      headline: "Backend engineer · 6 years · Go and Rust",
      location: "Bandung",
      major: null,
      university: null,
      accreditation: null,
      gpa_centi: null,
      experience_months: null,
      address: null,
      consent: "granted",
      document_ids: [],
      created_at: now(),
    },
  ],
  applications: [
    {
      id: applicationId,
      candidate_id: candidateId,
      job_id: jobId,
      stage: "review",
      priority: 2,
      created_at: now(),
      updated_at: now(),
      rejection_reason: null,
      rejected_by: null,
      talent_pool: false,
    },
  ],
  evaluations: [
    {
      id: uuid(),
      application_id: applicationId,
      rubric_id: "backend-v1",
      dimension_scores: { skills: 8500, impact: 7500 },
      overall_bp: 8100,
      sigma_bp: 220,
      runs: 3,
      evidence: [
        {
          dimension: "skills",
          quote: "Built a Rust ingestion pipeline handling 2M events per day.",
          source_document_id: uuid(),
          confidence_bp: 9000,
          page: 2,
        },
        {
          dimension: "impact",
          quote: "Reduced p99 latency from 900ms to 180ms across the checkout path.",
          source_document_id: uuid(),
          confidence_bp: 8400,
          page: 1,
        },
      ],
      flags: [],
      created_at: now(),
    },
  ],
  approvals: [
    {
      id: "AP-1042",
      kind: "payroll_sign_off",
      title: "Approve November payroll",
      summary: "1 employee · net Rp11.520.000 · no blocking anomalies",
      subject_type: "payroll_run",
      subject_id: payrollId,
      status: "open",
      priority: "urgent",
      due_on: new Date(Date.now() - 86400000).toISOString().slice(0, 10),
      requested_by: "mock-operator",
      created_at: now(),
      decided_by: null,
      decided_at: null,
      decision_note: null,
    },
    {
      id: "AP-1043",
      kind: "document",
      title: "Verify Ayu's contract",
      summary: "Fixed-term contract expires in 21 days",
      subject_type: "document",
      subject_id: uuid(),
      status: "open",
      priority: "high",
      due_on: null,
      requested_by: null,
      created_at: now(),
      decided_by: null,
      decided_at: null,
      decision_note: null,
    },
    {
      id: "AP-1044",
      kind: "rejection_override",
      title: "Reject Dimas above the merit floor",
      summary: "Score 81.0% is above the 60.0% floor; a named reason is required",
      subject_type: "application",
      subject_id: applicationId,
      status: "open",
      priority: "normal",
      due_on: null,
      requested_by: null,
      created_at: now(),
      decided_by: null,
      decided_at: null,
      decision_note: null,
    },
  ],
  audit: [
    makeAudit(0, "company.created", "company", "Nusantara Labs"),
    makeAudit(1, "operator.created", "operator", "Rina"),
    makeAudit(2, "employee.created", "employee", "Ayu Lestari"),
    makeAudit(3, "candidate.imported", "candidate", "Dimas Pratama"),
    makeAudit(4, "candidate.evaluated", "application", "81.0% · σ 2.2%"),
    makeAudit(5, "payroll.computed", "payroll_run", "November 2026"),
  ],
  leaveTypes: [
    {
      id: leaveTypeId,
      name: "Annual leave",
      annual_quota_x2: 24,
      carry_over_max_x2: 0,
      requires_attachment: false,
      active: true,
      paid: true,
    },
  ],
  balances: [
    {
      employee_id: ayuId,
      leave_type_id: leaveTypeId,
      year: 2026,
      entitled_x2: 24,
      adjustment_x2: 0,
      used_x2: 4,
      pending_x2: 0,
    },
  ],
  leaveRequests: [],
  checkins: [],
  documents: [
    {
      id: "doc-ktp-ayu",
      owner_type: "employee",
      owner_id: ayuId,
      filename: "KTP.pdf",
      mime_type: "application/pdf",
      sha256: "c".repeat(64),
      size_bytes: 48210,
      status: "verified",
      expires_on: "2030-01-15",
      uploaded_at: now(),
      verified_at: now(),
      verified_by: "Rina",
      rejection_reason: null,
      tags: ["identity"],
    },
    {
      id: "doc-cv-dimas",
      owner_type: "candidate",
      owner_id: candidateId,
      filename: "Dimas-Pratama-CV.pdf",
      mime_type: "application/pdf",
      sha256: "d".repeat(64),
      size_bytes: 96500,
      status: "pending",
      expires_on: null,
      uploaded_at: now(),
      verified_at: null,
      verified_by: null,
      rejection_reason: null,
      tags: ["cv"],
    },
  ],
  payroll: [],
  ratesSeeded: false,
  thrPolicyReviewed: false,
  askTurns: [],
  askProposals: [],
  provider: null,
  providerCheck: null,
  reviewCycles: [
    {
      id: "cycle-2026-h2",
      name: "2026 H2 review",
      status: "active",
      starts_on: "2026-07-01",
      ends_on: "2026-12-31",
      created_at: now(),
    },
  ],
  reviewAssignments: [
    {
      id: "assignment-1",
      cycle_id: "cycle-2026-h2",
      employee_id: ayuId,
      reviewer_name: "Budi Santoso",
      reviewer_email: "budi@example.com",
      status: "pending",
      form: {
        questions: [
          { key: "outcomes", prompt: "What outcomes did this person deliver?", kind: "text", required: true },
          { key: "collaboration", prompt: "How effectively did they collaborate?", kind: "rating", required: true },
        ],
      },
      response: null,
      created_at: now(),
      sent_at: null,
      submitted_at: null,
    },
  ],
  goals: [
    {
      id: "goal-1",
      employee_id: ayuId,
      title: "Ship the desktop beta",
      status: "active",
      due_on: "2026-12-15",
      progress_bp: 4_000,
      created_at: now(),
    },
  ],
  offboarding: {},
  schedules: [],
  interviews: [],
  interviewScorecards: [],
  interviewTranscripts: {},
  offers: [],
  messages: [
    {
      id: "message-queued-1",
      candidate_id: candidateId,
      application_id: applicationId,
      kind: "interview",
      channel: "email",
      subject: "Next steps for your application",
      body: "Hi Dimas Pratama, we would like to invite you to the next step.",
      status: "queued",
      direction: "outbound",
      created_at: now(),
      sent_at: null,
    },
  ],
  messageTemplates: [
    {
      id: "template-interview-invite",
      name: "Interview invitation",
      kind: "interview",
      channel: "email",
      subject: "Interview invitation",
      body: "Hi {name}, thank you for applying. We would like to invite you to an interview.",
      created_at: now(),
      updated_at: now(),
    },
    {
      id: "template-offer-next-steps",
      name: "Offer next steps",
      kind: "offer",
      channel: "whatsapp",
      subject: null,
      body: "Hi {name}, we are pleased to share the next steps for your offer.",
      created_at: now(),
      updated_at: now(),
    },
  ],
  feedback: [],
  retentionPolicies: [
    { id: "retention-candidate", record_type: "candidate", retention_months: 24, action: "purge", legal_basis: "consent", active: true },
    { id: "retention-employee_contact", record_type: "employee_contact", retention_months: 84, action: "anonymize", legal_basis: "statutory", active: true },
    { id: "retention-payroll_run", record_type: "payroll_run", retention_months: 120, action: "archive", legal_basis: "statutory", active: true },
  ],
  retentionHolds: [],
  erasureRequests: [],
  breaches: [
    {
      id: "breach-1",
      title: "Lost laptop",
      description: "HR laptop left in a taxi; disk is encrypted.",
      severity: "medium",
      status: "open",
      discovered_at: now(),
      contained_at: null,
      notified_at: null,
      steps: [],
      owner: "mock-operator",
    },
  ],
  loans: [],
  shifts: [{ id: "shift-1", name: "Pagi", start_minute: 480, end_minute: 1020, grace_minutes: 10, workdays_mask: 31 }],
  rateTables: [],
  messagingConfig: {
    config: {
      provider: "twilio",
      enabled: false,
      twilio_account_sid: "",
      twilio_sms_from: "",
      twilio_whatsapp_from: "",
      twilio_status_callback_url: null,
      meta_phone_number_id: "",
    },
    twilio_configured: false,
    meta_configured: false,
  },
  messagingOutbox: [
    {
      id: "msg-outbox-1",
      provider: "twilio",
      channel: "whatsapp",
      recipient_msisdn: "+6281234567890",
      sender_msisdn: null,
      purpose: "recruitment",
      template_id: null,
      body: "Hi Dimas Pratama, we would like to invite you to the next step.",
      status: "queued",
      provider_message_id: null,
      error: null,
      error_code: null,
      attempts: 0,
      candidate_id: candidateId,
      application_id: applicationId,
      employee_id: null,
      complaint_id: null,
      message_id: "message-queued-1",
      created_by: "mock-operator",
      created_at: now(),
      sent_at: null,
      updated_at: now(),
    },
  ],
  psychConfig: {
    config: {
      provider_id: "",
      min_aptitude_bp: null,
      required_scale_minimums: {},
    },
    secret_configured: false,
  },
  candidateInterviews: [],
  emailOutbox: [
    {
      id: "email-queued-1",
      event: "interview_invitation",
      to_address: "dimas@example.com",
      subject: "Next steps for your application",
      body: "Hi Dimas Pratama, we would like to invite you to the next step.",
      status: "queued",
      provider: "resend",
      provider_id: null,
      error: null,
      attempts: 0,
      created_at: now(),
      sent_at: null,
    },
    {
      id: "email-queued-2",
      event: "test",
      to_address: "hr@example.com",
      subject: "Test email",
      body: "HRAgents email delivery check.",
      status: "queued",
      provider: "resend",
      provider_id: null,
      error: null,
      attempts: 0,
      created_at: now(),
      sent_at: null,
    },
  ],
  documentRequests: [
    {
      id: "docreq-1",
      employee_id: ayuId,
      document_type: "KTP",
      status: "requested",
      requested_at: now(),
      due_on: "2026-11-10",
      document_id: null,
      note: null,
    },
  ],
};

state.onboarding[ayuId] = {
  id: uuid(),
  employee_id: ayuId,
  template_name: "Standard onboarding",
  status: "in_progress",
  steps: [
    {
      key: "contract",
      title: "Sign employment contract",
      category: "documents",
      required: true,
      status: "done",
      due_date: null,
      completed_at: now(),
      completed_by: "Rina",
      document_request_id: null,
      notes: null,
    },
    {
      key: "identity",
      title: "Collect KTP, NPWP, and BPJS details",
      category: "documents",
      required: true,
      status: "done",
      due_date: null,
      completed_at: now(),
      completed_by: "Rina",
      document_request_id: null,
      notes: null,
    },
    {
      key: "payroll",
      title: "Complete payroll and bank profile",
      category: "payroll",
      required: true,
      status: "pending",
      due_date: null,
      completed_at: null,
      completed_by: null,
      document_request_id: null,
      notes: null,
    },
    {
      key: "laptop",
      title: "Issue laptop and equipment",
      category: "assets",
      required: true,
      status: "pending",
      due_date: null,
      completed_at: null,
      completed_by: null,
      document_request_id: null,
      notes: null,
    },
    {
      key: "accounts",
      title: "Create accounts and access",
      category: "access",
      required: true,
      status: "pending",
      due_date: null,
      completed_at: null,
      completed_by: null,
      document_request_id: null,
      notes: null,
    },
    {
      key: "intro",
      title: "Schedule first-week intro",
      category: "people",
      required: true,
      status: "pending",
      due_date: null,
      completed_at: null,
      completed_by: null,
      document_request_id: null,
      notes: null,
    },
  ],
  created_at: now(),
  completed_at: null,
};

function payrollFixture(): PayrollRun {
  const line = {
    employee_id: ayuId,
    employee_name: "Ayu Lestari",
    base_salary: idr(10_000_000),
    allowances: idr(2_000_000),
    overtime_pay: 0,
    bonus: 0,
    additional_allowance: 0,
    gross: idr(12_000_000),
    bpjs_kesehatan_employee: idr(120_000),
    bpjs_jht_employee: idr(240_000),
    bpjs_jp_employee: idr(120_000),
    pph21: 0,
    other_deductions: 0,
    loan_deduction: 0,
    total_deductions: idr(480_000),
    net: idr(11_520_000),
    bpjs_kesehatan_employer: idr(480_000),
    bpjs_jht_employer: idr(444_000),
    bpjs_jp_employer: idr(240_000),
    bpjs_jkk_employer: idr(28_800),
    bpjs_jkm_employer: idr(36_000),
    employer_cost: idr(1_228_800),
    thr_months_bp: null,
    severance_pay: 0,
    leave_payout: 0,
    notes: [],
  };
  return {
    id: payrollId,
    kind: "monthly",
    period: "2026-11-01",
    status: "computed",
    lines: [line],
    anomalies: [],
    totals: {
      employees: 1,
      gross: idr(12_000_000),
      net: idr(11_520_000),
      employee_deductions: idr(480_000),
      employer_cost: idr(1_228_800),
      pph21: 0,
    },
    rate_table_ids: [],
    operator_inputs: [],
    created_at: now(),
    computed_at: now(),
    approved_at: null,
    approved_by: null,
        computed_by: null,
    supersede_reason: null,
  };
}
state.payroll = [payrollFixture()];

function requireSession(): SessionView {
  if (!state.session || state.session.locked) {
    throw { code: "E_UNAUTHENTICATED", message: "Sign in to continue" };
  }
  return state.session;
}

function sessionView(): SessionView {
  return state.session as SessionView;
}

function findEmployee(id: string): Employee {
  const employee = state.employees.find((item) => item.id === id);
  if (!employee) throw { code: "E_NOT_FOUND", message: "Employee not found" };
  return employee;
}

function rustKeywords(dimension: { key: string; label: string }): string[] {
  const base = [...dimension.key.split(/[_-]/), ...dimension.label.split(/[ _-]/)]
    .map((s) => s.toLowerCase())
    .filter((s) => s.length >= 3);
  const generic = [
    "built", "led", "managed", "designed", "delivered", "improved", "responsible",
    "coordinated", "trained", "achieved", "pengalaman", "membuat", "mengelola",
    "memimpin", "bertanggung",
  ];
  const extra: Record<string, string[]> = {
    skills: ["rust", "python", "sql", "typescript", "built", "engineer", "excel", "accounting", "nursing", "teaching", "selling", "design"],
    impact: ["led", "reduced", "increased", "shipped", "latency", "revenue", "improved", "saved", "grew", "meningkat"],
    systems: ["designed", "architecture", "pipeline", "migration", "scale", "process", "system", "proses"],
    communication: ["presented", "wrote", "negotiated", "client", "stakeholder", "komunikasi"],
    experience: ["years", "experience", "worked", "pengalaman", "tahun"],
    education: ["degree", "bachelor", "master", "diploma", "sarjana", "universitas", "school"],
    certification: ["certified", "license", "sertifikasi", "lisensi", "credential"],
  };
  const set = new Set([...base, ...(extra[dimension.key] ?? generic), ...generic]);
  return [...set];
}

function rustExtract(
  text: string,
  rubric: { dimensions: { key: string; label: string }[] },
): { scores: Record<string, number>; evidence: Evaluation["evidence"] } {
  const sentences = text.split(/[.:\n;]/).map((s) => s.trim()).filter((s) => s.length >= 8);
  const lower = sentences.map((s) => s.toLowerCase());
  const scores: Record<string, number> = {};
  const evidence: Evaluation["evidence"] = [];
  for (const dimension of rubric.dimensions) {
    const keywords = rustKeywords(dimension);
    let hits = 0;
    let best: { index: number; count: number } | null = null;
    for (let i = 0; i < lower.length; i++) {
      let count = 0;
      for (const kw of keywords) {
        if (lower[i].includes(kw)) count++;
      }
      if (count > 0) {
        hits += count;
        if (!best || count > best.count) best = { index: i, count };
      }
    }
    scores[dimension.key] = Math.min(10_000, hits * 3000);
    if (best) {
      evidence.push({
        dimension: dimension.key,
        quote: sentences[best.index].slice(0, 240),
        source_document_id: crypto.randomUUID(),
        confidence_bp: Math.min(10_000, 6000 + best.count * 1000),
        page: null,
      });
    }
  }
  return { scores, evidence };
}

function evaluate(input: {
  application_id: string;
  rubric: { id: string; merit_floor_bp: number; sigma_limit_bp: number; dimensions: { key: string; weight_bp: number }[] };
  runs: { dimension_scores: Record<string, number> }[];
  evidence: Evaluation["evidence"];
}, _documentText?: string): EvaluationView {
  const dimensionScores: Record<string, number> = {};
  for (const dimension of input.rubric.dimensions) {
    const values = input.runs.map((run) => run.dimension_scores[dimension.key] ?? 0);
    const mean = values.reduce((a, b) => a + b, 0) / Math.max(values.length, 1);
    dimensionScores[dimension.key] = Math.round(mean);
  }
  let overall = 0;
  for (const dimension of input.rubric.dimensions) {
    overall += (dimensionScores[dimension.key] ?? 0) * (dimension.weight_bp / 10_000);
  }
  overall = Math.round(overall);
  const perRun = input.runs.map((run) => {
    let total = 0;
    for (const dimension of input.rubric.dimensions) {
      total += (run.dimension_scores[dimension.key] ?? 0) * (dimension.weight_bp / 10_000);
    }
    return total;
  });
  let sigma = 0;
  if (perRun.length > 1) {
    const mean = perRun.reduce((a, b) => a + b, 0) / perRun.length;
    const variance = perRun.reduce((a, b) => a + (b - mean) * (b - mean), 0) / perRun.length;
    sigma = Math.round(Math.sqrt(variance));
  }
  const flags: string[] = [];
  if (sigma > input.rubric.sigma_limit_bp) flags.push("inconsistent_extraction");
  for (const dimension of input.rubric.dimensions) {
    if (!input.evidence.some((e) => e.dimension === dimension.key)) {
      flags.push(`missing_evidence:${dimension.key}`);
    }
  }
  const evaluation: Evaluation = {
    id: uuid(),
    application_id: input.application_id,
    rubric_id: input.rubric.id,
    dimension_scores: dimensionScores,
    overall_bp: overall,
    sigma_bp: sigma,
    runs: input.runs.length,
    evidence: input.evidence,
    flags,
    created_at: now(),
  };
  state.evaluations = state.evaluations.filter((item) => item.application_id !== input.application_id);
  state.evaluations.push(evaluation);
  const policy =
    overall >= input.rubric.merit_floor_bp
      ? { GatedRejection: { requires_signoff: true } }
      : "HumanReview";
  const application = state.applications.find((item) => item.id === input.application_id);
  const candidate = state.candidates.find((item) => item.id === application?.candidate_id);
  return { evaluation, policy, candidate_name: candidate?.full_name ?? "Candidate" };
}


function interviewRubricFor(applicationId: string) {
  const application = state.applications.find((item) => item.id === applicationId);
  const rubric = (application && state.jobRubrics[application.job_id]) || state.jobRubrics[jobId];
  return rubric ?? {
    id: "default-v1", name: "General", merit_floor_bp: 6000, sigma_limit_bp: 500,
    dimensions: [{ key: "general", label: "General", weight_bp: 10000 }],
  } as Rubric;
}

function interviewAggregate(session: InterviewSession): InterviewView["aggregate"] {
  const rubric = JSON.parse(session.rubric_json) as Rubric;
  const submitted = state.interviewScorecards.filter(
    (card) => card.session_id === session.id && card.status === "submitted",
  );
  const flags: string[] = [];
  if (submitted.length === 0) flags.push("no_submitted_scorecards");
  if (submitted.length === 1) flags.push("single_rater");
  const means: Record<string, number> = {};
  let weighted = 0;
  let weightTotal = 0;
  for (const dimension of rubric.dimensions) {
    const values = submitted.flatMap((card) =>
      card.ratings.filter((r) => r.dimension_key === dimension.key).map((r) => r.rating),
    );
    if (values.length === 0) {
      flags.push(`missing_dimension:${dimension.key}`);
      continue;
    }
    if (Math.max(...values) - Math.min(...values) >= 3) flags.push(`disagreement:${dimension.key}`);
    const hasEvidence = submitted.some((card) =>
      card.ratings.some((r) => r.dimension_key === dimension.key && r.evidence.length > 0),
    );
    if (!hasEvidence) flags.push(`missing_evidence:${dimension.key}`);
    const mean = Math.round((values.reduce((a, b) => a + b, 0) / values.length) * 100);
    means[dimension.key] = mean;
    weighted += (mean / 100) * (dimension.weight_bp / 10000);
    weightTotal += dimension.weight_bp;
  }
  return {
    session_id: session.id,
    submitted_scorecards: submitted.length,
    dimension_mean_centi: means,
    weighted_average_centi: weightTotal > 0 ? Math.round((weighted / (weightTotal / 10000)) * 100) : null,
    flags,
    computed_at: now(),
  };
}

function interviewView(session: InterviewSession): InterviewView {
  return {
    session,
    scorecards: state.interviewScorecards.filter((card) => card.session_id === session.id),
    aggregate: interviewAggregate(session),
  };
}

function requireInterviewSession(id: string): InterviewSession {
  const session = state.interviews.find((item) => item.id === id);
  if (!session) throw { code: "E_NOT_FOUND", message: "Interview session not found" };
  return session;
}

function requireInterviewConsent(applicationId: string) {
  const application = state.applications.find((item) => item.id === applicationId);
  const candidate = application ? state.candidates.find((item) => item.id === application.candidate_id) : null;
  if (!candidate || candidate.consent !== "granted") {
    throw { code: "E_CONSENT_REQUIRED", message: "candidate consent is not granted; interview work is blocked" };
  }
  return candidate;
}

export async function mock<T>(name: string, args: Record<string, unknown>): Promise<T> {
  const sleep = () => new Promise((resolve) => setTimeout(resolve, 80));
  await sleep();
  switch (name) {
    case "app_info":
      return {
        name: "HRAgents",
        version: "0.1.0-preview",
        company: state.company,
        setup_required: state.setupRequired,
        role: state.session ? "hr_operator" : null,
        recovery_required: state.recoveryRequired,
        restore_interrupted: null,
      } satisfies AppInfo as T;
    case "company_profile":
      requireSession();
      return {
        legal_name: state.company ?? "Nusantara Labs",
        npwp: null,
        address: null,
      } as T;
    case "import_employees_csv": {
      requireSession();
      return { imported: 0, errors: ["Browser preview does not import CSV files"] } as T;
    }
    case "update_company": {
      requireSession();
      state.company = String(args.legal_name);
      return {
        legal_name: state.company,
        npwp: args.npwp ? String(args.npwp) : null,
        address: args.address ? String(args.address) : null,
      } as T;
    }
    case "setup_first_run": {
      const input = args.input as { company_name: string; operator_name: string; password: string };
      state.company = input.company_name;
      state.setupRequired = false;
      state.recoveryRequired = false;
      state.session = {
        operator_id: "mock-operator",
        display_name: input.operator_name,
        role: "hr_operator",
        started_at: now(),
        last_activity_at: now(),
        locked: false,
        reauth_fresh: true,
      };
      return sessionView() as T;
    }
    case "recover_with_key": {
      const key = String(args.key ?? "").trim();
      if (!/^[0-9a-f]{64}$/i.test(key)) {
        throw { code: "E_RECOVERY_KEY", message: "The recovery key must be 64 hexadecimal characters." };
      }
      if (!String(args.username ?? "").trim() || !String(args.password ?? "")) {
        throw { code: "E_UNAUTHENTICATED", message: "Username and password are required." };
      }
      state.recoveryRequired = false;
      state.session = {
        operator_id: "mock-operator",
        display_name: "Rina",
        role: "hr_operator",
        started_at: now(),
        last_activity_at: now(),
        locked: false,
        reauth_fresh: true,
      };
      return sessionView() as T;
    }
    case "recover_enroll_operator": {
      const key = String(args.key ?? "").trim();
      if (!/^[0-9a-f]{64}$/i.test(key)) {
        throw { code: "E_RECOVERY_KEY", message: "The recovery key must be 64 hexadecimal characters." };
      }
      if (!String(args.username ?? "").trim() || !String(args.password ?? "") || !String(args.display_name ?? "").trim()) {
        throw { code: "E_UNAUTHENTICATED", message: "Username, display name and password are required." };
      }
      state.recoveryRequired = false;
      state.session = {
        operator_id: "mock-operator",
        display_name: String(args.display_name),
        role: "hr_operator",
        started_at: now(),
        last_activity_at: now(),
        locked: false,
        reauth_fresh: true,
      };
      return sessionView() as T;
    }
    case "login": {
      if (!(args.password as string)) throw { code: "E_UNAUTHENTICATED", message: "Password required" };
      state.recoveryRequired = false;
      state.session = {
        operator_id: "mock-operator",
        display_name: "Rina",
        role: "hr_operator",
        started_at: now(),
        last_activity_at: now(),
        locked: false,
        reauth_fresh: true,
      };
      return sessionView() as T;
    }
    case "logout":
      state.session = null;
      return undefined as T;
    case "lock":
      requireSession();
      state.session = { ...sessionView(), locked: true };
      return undefined as T;
    case "unlock":
    case "reauth":
      state.session = { ...sessionView(), locked: false, reauth_fresh: true, last_activity_at: now() };
      return sessionView() as T;
    case "current_session":
      return sessionView() as T;
    case "today": {
      requireSession();
      return {
        approvals: state.approvals.filter((approval) => approval.status === "open"),
        open_onboarding: Object.values(state.onboarding)
          .filter((plan) => plan.status === "in_progress")
          .map((plan) => {
            const employee = state.employees.find((item) => item.id === plan.employee_id);
            const done = plan.steps.filter((step) => step.status === "done").length;
            return `${employee?.full_name ?? "Employee"} — ${plan.template_name} (${done}/${plan.steps.length})`;
          }),
        expiring_documents: [],
        recent_audit: [...state.audit].reverse().slice(0, 8),
        headcount: state.employees.filter((employee) => employee.status !== "exited").length,
      } satisfies TodayView as T;
    }
    case "employee": {
      requireSession();
      const employee = state.employees.find((item) => item.id === String(args.employee_id));
      if (!employee) throw { code: "E_NOT_FOUND", message: "Employee not found" };
      return employee as T;
    }
    case "list_employees_page": {
      requireSession();
      const limit = Number(args.limit ?? 500);
      const offset = Number(args.offset ?? 0);
      const sorted = [...state.employees].sort((a, b) => a.full_name.localeCompare(b.full_name));
      return { items: sorted.slice(offset, offset + limit), total: sorted.length, limit, offset } as T;
    }
    case "list_applications_page": {
      requireSession();
      const limit = Number(args.limit ?? 500);
      const offset = Number(args.offset ?? 0);
      const job = args.job_id ? String(args.job_id) : null;
      const stage = args.stage ? String(args.stage) : null;
      const query = args.query ? String(args.query).toLowerCase() : null;
      const sort = args.sort ? String(args.sort) : "newest";
      const candidateById = new Map(state.candidates.map((item) => [item.id, item]));
      let filtered = state.applications
        .filter((item) => !job || item.job_id === job)
        .filter((item) => !stage || item.stage === stage)
        .filter((item) => {
          if (!query) return true;
          const person = candidateById.get(item.candidate_id);
          return `${person?.full_name ?? ""} ${person?.email ?? ""} ${person?.headline ?? ""}`
            .toLowerCase()
            .includes(query);
        })
        .map((item) => ({ ...item, candidate_name: candidateById.get(item.candidate_id)?.full_name ?? null }));
      if (sort === "oldest") filtered.sort((a, b) => a.created_at.localeCompare(b.created_at));
      else if (sort === "name") filtered.sort((a, b) => (a.candidate_name ?? "").localeCompare(b.candidate_name ?? ""));
      else if (sort === "stage") {
        const order = ["imported", "screening", "review", "interview", "offer", "hired", "rejected", "withdrawn"];
        filtered.sort((a, b) => order.indexOf(a.stage) - order.indexOf(b.stage) || b.created_at.localeCompare(a.created_at));
      } else filtered.sort((a, b) => b.created_at.localeCompare(a.created_at));
      return { items: filtered.slice(offset, offset + limit), total: filtered.length, limit, offset } as T;
    }
    case "candidate": {
      requireSession();
      const found = state.candidates.find((item) => item.id === String(args.candidate_id));
      if (!found) throw { code: "E_NOT_FOUND", message: "Candidate not found" };
      return found as T;
    }
    case "export_candidate_packet": {
      requireSession();
      const found = state.candidates.find((item) => item.id === String(args.candidate_id));
      if (!found) throw { code: "E_NOT_FOUND", message: "Candidate not found" };
      return {
        filename: "candidate-packet.zip",
        base64: btoa("PK\x05\x06" + "\0".repeat(18)),
        file_count: 2,
      } as T;
    }
    case "application": {
      requireSession();
      const found = state.applications.find((item) => item.id === String(args.application_id));
      if (!found) throw { code: "E_NOT_FOUND", message: "Application not found" };
      return {
        ...found,
        candidate_name: state.candidates.find((item) => item.id === found.candidate_id)?.full_name ?? null,
      } as T;
    }
    case "applications_for_candidate": {
      requireSession();
      return state.applications.filter((item) => item.candidate_id === String(args.candidate_id)) as T;
    }
    case "payroll_run_summaries_page": {
      requireSession();
      const limit = Number(args.limit ?? 500);
      const offset = Number(args.offset ?? 0);
      const summaries = state.payroll.map(({ lines: _lines, rate_table_ids: _tables, operator_inputs: _inputs, ...rest }) => rest);
      return { items: summaries.slice(offset, offset + limit), total: summaries.length, limit, offset } as T;
    }
    case "list_contracts":
      return mockContracts.filter((contract) => !args.employee_id || contract.employee_id === args.employee_id) as T;
    case "create_contract": {
      const input = args.input as { employee_id: string; kind: Contract["kind"]; start_date: string; end_date: string | null };
      const contract: Contract = {
        id: `contract-${mockContracts.length + 1}`,
        employee_id: input.employee_id,
        kind: input.kind,
        start_date: input.start_date,
        end_date: input.end_date,
        status: "active",
        document_id: null,
        created_at: now(),
      };
      mockContracts.push(contract);
      return contract as T;
    }
    case "terminate_contract": {
      const contract = mockContracts.find((item) => item.id === args.contract_id);
      if (!contract) throw { code: "E_NOT_FOUND", message: "Contract not found" };
      contract.status = "terminated";
      contract.end_date = String(args.on);
      return contract as T;
    }
    case "create_employee": {
      requireSession();
      const input = args.input as Record<string, unknown>;
      const employee = makeEmployee(
        uuid(),
        String(input.employee_no),
        String(input.full_name),
        String(input.job_title),
        String(input.org_unit),
        String(input.email ?? ""),
      );
      employee.hire_date = String(input.hire_date);
      employee.dependents = Number(input.dependents ?? 0);
      employee.jkk_risk_class = Number(input.jkk_risk_class ?? 1);
      employee.bank_name = (input.bank_name as string) ?? null;
      employee.bank_account = (input.bank_account as string) ?? null;
      state.employees.push(employee);
      state.audit.push(makeAudit(state.audit.length, "employee.created", "employee", employee.full_name));
      return employee as T;
    }
    case "start_onboarding": {
      requireSession();
      const employeeId = String(args.employee_id);
      const employee = findEmployee(employeeId);
      const template = String(args.template ?? "Standard onboarding");
      const steps = [
        ["contract", "Sign employment contract", "documents"],
        ["identity", "Collect KTP, NPWP, and BPJS details", "documents"],
        ["payroll", "Complete payroll and bank profile", "payroll"],
        ["laptop", "Issue laptop and equipment", "assets"],
        ["accounts", "Create accounts and access", "access"],
        ["intro", "Schedule first-week intro", "people"],
      ].map(([key, title, category]) => ({
        key,
        title,
        category,
        required: true,
        status: "pending" as const,
        due_date: null,
        completed_at: null,
        completed_by: null,
        document_request_id: null,
        notes: null,
      }));
      const plan: OnboardingPlan = {
        id: uuid(),
        employee_id: employee.id,
        template_name: template,
        status: "in_progress",
        steps,
        created_at: now(),
        completed_at: null,
      };
      state.onboarding[employee.id] = plan;
      state.audit.push(makeAudit(state.audit.length, "onboarding.started", "onboarding_plan", employee.full_name));
      return plan as T;
    }
    case "onboarding_for":
      requireSession();
      return (state.onboarding[String(args.employee_id)] ?? null) as T;
    case "complete_onboarding_step": {
      requireSession();
      const plan = state.onboarding[String(args.employee_id)];
      if (!plan) throw { code: "E_NOT_FOUND", message: "Onboarding plan not found" };
      const step = plan.steps.find((item) => item.key === String(args.step_key));
      if (!step) throw { code: "E_NOT_FOUND", message: "Step not found" };
      step.status = "done";
      step.completed_at = now();
      step.completed_by = "Rina";
      if (plan.steps.every((item) => item.status === "done" || item.status === "skipped")) {
        plan.status = "completed";
        plan.completed_at = now();
      }
      state.audit.push(
        makeAudit(state.audit.length, "onboarding.step_completed", "onboarding_plan", step.title),
      );
      return plan as T;
    }
    case "list_jobs":
      requireSession();
      return [...state.jobs] as T;
    case "create_job_requisition": {
      requireSession();
      const input = args.input as JobRequisitionInput;
      const job: Job = {
        id: uuid(),
        title: String(input.title),
        org_unit: String(input.org_unit),
        location: String(input.location ?? "Jakarta"),
        employment_type: String(input.employment_type ?? "full_time"),
        status: "draft",
        openings: Number(input.openings ?? 1),
        rubric_id: null,
        created_at: now(),
        description: input.description ?? null,
        requisition_no: input.requisition_no ?? null,
        requested_by: input.requested_by ?? null,
        justification: input.justification ?? null,
        approved_by: null,
        approved_at: null,
        posting_channels: [...(input.posting_channels ?? [])],
        fad_required_majors: [...(input.fad_required_majors ?? [])],
        fad_min_gpa_centi: input.fad_min_gpa_centi ?? null,
        fad_min_experience_months: input.fad_min_experience_months ?? null,
        fad_min_accreditation: input.fad_min_accreditation ?? null,
        expires_on: input.expires_on ?? null,
      };
      state.jobs.push(job);
      return job as T;
    }
    case "decide_job_requisition": {
      requireSession();
      const approve = Boolean(args.approve);
      let job = state.jobs.find((item) => item.id === String(args.job_id));
      if (!job) {
        job = {
          id: String(args.job_id),
          title: "Job",
          org_unit: "Company",
          location: "Jakarta",
          employment_type: "full_time",
          status: approve ? "open" : "closed",
          openings: 1,
          rubric_id: null,
          created_at: now(),
          description: null,
          requisition_no: null,
          requested_by: null,
          justification: null,
          approved_by: approve ? "mock-operator" : null,
          approved_at: approve ? now() : null,
          posting_channels: [],
          fad_required_majors: [],
          fad_min_gpa_centi: null,
          fad_min_experience_months: null,
          fad_min_accreditation: null,
        };
        state.jobs.push(job);
        return job as T;
      }
      job.status = approve ? "open" : "closed";
      if (approve) {
        job.approved_by = "mock-operator";
        job.approved_at = now();
      }
      return job as T;
    }
    case "fad_report":
      requireSession();
      return { checks: [], eligible: true, complete: true, configured: false } as T;
    case "dck_report":
      requireSession();
      return { fields: [], complete: false } as T;
    case "confirm_fad_reject": {
      requireSession();
      const application = state.applications.find((item) => item.id === String(args.application_id));
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      application.stage = "rejected";
      application.rejection_reason = String(args.reason ?? "");
      application.rejected_by = "mock-operator";
      application.updated_at = now();
      return application as T;
    }
    case "record_assessment": {
      requireSession();
      const input = args.input as {
        application_id: string;
        kind: string;
        source: string;
        external_ref?: string | null;
        dominant_bucket?: string | null;
        aptitude_bp?: number | null;
        passed_standard?: boolean | null;
        note?: string | null;
      };
      const assessment: Assessment = {
        id: uuid(),
        application_id: String(input.application_id),
        kind: input.kind === "final_review" ? "final_review" : "psikotes",
        source: String(input.source),
        external_ref: input.external_ref ?? null,
        dominant_bucket: input.dominant_bucket ?? null,
        aptitude_bp: input.aptitude_bp ?? null,
        passed_standard: input.passed_standard ?? null,
        override_passed: false,
        override_reason: null,
        payload_json: null,
        note: input.note ?? null,
        recorded_by: "mock-operator",
        created_at: now(),
      };
      return assessment as T;
    }
    case "override_assessment": {
      requireSession();
      const assessment: Assessment = {
        id: String(args.assessment_id),
        application_id: applicationId,
        kind: "psikotes",
        source: "hr_manual",
        external_ref: null,
        dominant_bucket: null,
        aptitude_bp: null,
        passed_standard: false,
        override_passed: true,
        override_reason: String(args.reason ?? ""),
        payload_json: null,
        note: null,
        recorded_by: "mock-operator",
        created_at: now(),
      };
      return assessment as T;
    }
    case "assessments_for":
      requireSession();
      return [] as T;
    case "set_talent_pool": {
      requireSession();
      const application = state.applications.find((item) => item.id === String(args.application_id));
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      application.talent_pool = Boolean(args.enabled);
      application.updated_at = now();
      return application as T;
    }
    case "request_user_interview": {
      requireSession();
      const approval: ApprovalRequest = {
        id: `AP-${uuid().slice(0, 8)}`,
        kind: "user_interview",
        title: "DAA: user interview approval",
        summary: String(args.note ?? ""),
        subject_type: "application",
        subject_id: String(args.application_id),
        status: "open",
        priority: "normal",
        due_on: null,
        requested_by: "mock-operator",
        created_at: now(),
        decided_by: null,
        decided_at: null,
        decision_note: null,
      };
      state.approvals.unshift(approval);
      return approval as T;
    }
    case "pending_approvals_for_application":
      requireSession();
      return [] as T;
    case "record_final_review": {
      requireSession();
      const input = args.input as {
        application_id: string;
        documents_verified: boolean;
        evaluation_reviewed: boolean;
        user_approved: boolean;
        note?: string | null;
      };
      const assessment: Assessment = {
        id: uuid(),
        application_id: String(input.application_id),
        kind: "final_review",
        source: "hr_manual",
        external_ref: null,
        dominant_bucket: null,
        aptitude_bp: null,
        passed_standard: Boolean(input.documents_verified && input.evaluation_reviewed && input.user_approved),
        override_passed: false,
        override_reason: null,
        payload_json: JSON.stringify({
          documents_verified: Boolean(input.documents_verified),
          evaluation_reviewed: Boolean(input.evaluation_reviewed),
          user_approved: Boolean(input.user_approved),
          note: input.note ?? null,
        }),
        note: input.note ?? null,
        recorded_by: "mock-operator",
        created_at: now(),
      };
      return assessment as T;
    }
    case "recommendation":
      requireSession();
      return {
        band: "consider",
        combined_bp: 6000,
        reasons: [],
        fad_eligible: true,
        assessment_blocked: false,
        evaluation_bp: 6000,
        interview_weighted_centi: null,
      } as T;
    case "export_career_jobs":
      requireSession();
      return 4096 as T;
    case "import_web_applications":
      requireSession();
      return { imported: 0, skipped: 0, assessments: 0, application_ids: [] } as T;
    case "job_rubric": {
      requireSession();
      const id = String(args.job_id);
      if (state.jobRubrics[id]) return state.jobRubrics[id] as T;
      const job = state.jobs.find((j) => j.id === id);
      if (!job) throw { code: "E_NOT_FOUND", message: "Job not found" };
      return null as T;
    }
    case "save_job_rubric": {
      requireSession();
      const id = String(args.job_id);
      const rubric = args.rubric as Rubric;
      if (!rubric || !Array.isArray(rubric.dimensions) || rubric.dimensions.length === 0) {
        throw { code: "E_RUBRIC_EMPTY", message: "A rubric needs at least one dimension" };
      }
      const total = rubric.dimensions.reduce((s, d) => s + Number(d.weight_bp ?? 0), 0);
      if (total !== 10_000) {
        throw { code: "E_RUBRIC_WEIGHTS", message: `Dimension weights must sum to 10000 bp, got ${total}` };
      }
      state.jobRubrics[id] = rubric;
      const job = state.jobs.find((j) => j.id === id);
      if (job) job.rubric_id = rubric.id;
      return rubric as T;
    }
    case "import_candidate": {
      requireSession();
      const input = args.input as Record<string, unknown>;
      const candidate: Candidate = {
        id: uuid(),
        full_name: String(input.full_name),
        email: (input.email as string) ?? null,
        phone: (input.phone as string) ?? null,
        source: String(input.source ?? "Manual"),
        headline: (input.headline as string) ?? null,
        location: null,
        consent: (input.consent as Candidate["consent"]) ?? "pending",
        document_ids: [],
        created_at: now(),
      };
      const application: Application = {
        id: uuid(),
        candidate_id: candidate.id,
        job_id: String(input.job_id),
        stage: "imported",
        priority: 0,
        created_at: now(),
        updated_at: now(),
        rejection_reason: null,
        rejected_by: null,
        talent_pool: false,
      };
      const documentInput = input.document as
        | { filename?: string; mime_type?: string }
        | null
        | undefined;
      if (documentInput) {
        const document: Document = {
          id: uuid(),
          owner_type: "candidate",
          owner_id: candidate.id,
          filename: String(documentInput.filename ?? "document"),
          mime_type: String(documentInput.mime_type ?? "application/octet-stream"),
          sha256: "0".repeat(64),
          size_bytes: 0,
          status: "pending",
          expires_on: null,
          uploaded_at: now(),
          verified_at: null,
          verified_by: null,
          rejection_reason: null,
          tags: ["cv"],
        };
        state.documents.push(document);
        candidate.document_ids.push(document.id);
      }
      state.candidates.push(candidate);
      state.applications.push(application);
      state.audit.push(makeAudit(state.audit.length, "candidate.imported", "candidate", candidate.full_name));
      return [candidate, application] as T;
    }
    case "evaluate_from_text": {
      requireSession();
      const input = args as {
        application_id: string;
        document_text: string;
        rubric: {
          id: string;
          merit_floor_bp: number;
          sigma_limit_bp: number;
          dimensions: { key: string; label: string; weight_bp: number }[];
        };
      };
      const { scores, evidence } = rustExtract(input.document_text, input.rubric);
      const runs = [1, 2, 3].map(() => ({ dimension_scores: { ...scores } }));
      return evaluate({
        application_id: input.application_id,
        rubric: input.rubric,
        runs,
        evidence,
      }) as T;
    }
    case "reject_candidate": {
      requireSession();
      const reason = String(args.reason ?? "");
      if (reason.trim().length < 10) {
        throw { code: "E_REJECT_REASON", message: "A rejection needs a reason of at least 10 characters" };
      }
      const application = state.applications.find((item) => item.id === String(args.application_id));
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      application.stage = "rejected";
      application.rejection_reason = reason;
      application.rejected_by = "mock-operator";
      const candidate = state.candidates.find((item) => item.id === application.candidate_id);
      state.audit.push(
        makeAudit(state.audit.length, "candidate.rejected", "application", candidate?.full_name ?? ""),
      );
      return application as T;
    }
    case "withdraw_application": {
      requireSession();
      const reason = String(args.reason ?? "").trim();
      if (reason.length < 10) {
        throw { code: "E_REJECT_REASON", message: "recording a withdrawal needs a reason of at least 10 characters" };
      }
      const application = state.applications.find((item) => item.id === String(args.application_id));
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      if (application.stage === "rejected" || application.stage === "hired" || application.stage === "withdrawn") {
        throw { code: "E_APPLICATION_CLOSED", message: "this application is already closed (rejected/hired/withdrawn)" };
      }
      application.stage = "withdrawn";
      application.rejection_reason = reason;
      application.updated_at = now();
      const candidate = state.candidates.find((item) => item.id === application.candidate_id);
      state.audit.push(
        makeAudit(state.audit.length, "application.withdrawn", "application", candidate?.full_name ?? ""),
      );
      return application as T;
    }
    case "search_candidates": {
      requireSession();
      const needle = String(args.query ?? "").trim().toLowerCase();
      const limit = Number(args.limit ?? 30);
      const hits = needle
        ? state.candidates.filter((candidate) =>
            `${candidate.full_name} ${candidate.email ?? ""} ${candidate.headline ?? ""}`
              .toLowerCase()
              .includes(needle),
          )
        : [...state.candidates].reverse();
      return hits.slice(0, limit) as T;
    }
    case "extract_and_evaluate": {
      requireSession();
      const application = state.applications.find((item) => item.id === String(args.application_id));
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      const doc = state.documents.find((item) => item.id === String(args.document_id));
      if (!doc) throw { code: "E_NOT_FOUND", message: "Document not found" };
      const rubric = args.rubric as {
        id: string;
        merit_floor_bp: number;
        sigma_limit_bp: number;
        dimensions: { key: string; label: string; weight_bp: number }[];
      };
      const text = `${doc.filename} parsed text. Built a Rust ingestion pipeline handling 2M events per day. Reduced p99 latency from 900ms to 180ms. Managed a team of three and delivered training for new hires.`;
      const { scores, evidence } = rustExtract(text, rubric);
      const fixed = evidence.length > 0 ? evidence : [
        {
          dimension: rubric.dimensions[0]?.key ?? "skills",
          quote: "Built a Rust ingestion pipeline handling 2M events per day.",
          source_document_id: doc.id ?? crypto.randomUUID(),
          confidence_bp: 8800,
          page: null,
        },
      ];
      return evaluate({
        application_id: application.id,
        rubric,
        runs: [1, 2, 3].map(() => ({ dimension_scores: { ...scores } })),
        evidence: fixed,
      }, text) as T;
    }
    case "extract_with_provider": {
      requireSession();
      const rubric = args.rubric as {
        id: string;
        merit_floor_bp: number;
        sigma_limit_bp: number;
        dimensions: { key: string; label: string; weight_bp: number }[];
      };
      return evaluate({
        application_id: String(args.application_id),
        rubric,
        runs: [
          { dimension_scores: { skills: 8600, impact: 7600 } },
          { dimension_scores: { skills: 8400, impact: 7400 } },
        ],
        evidence: [
          {
            dimension: "skills",
            quote: String(args.document_text).slice(0, 160),
            source_document_id: crypto.randomUUID(),
            confidence_bp: 8700,
            page: null,
          },
        ],
      }, String(args.document_text)) as T;
    }
    case "create_interview_session": {
      requireSession();
      const application = state.applications.find((item) => item.id === String(args.application_id));
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      if (application.stage !== "interview" && application.stage !== "offer") {
        throw { code: "E_INTERVIEW_STAGE", message: "move the application to the interview stage before starting an interview" };
      }
      requireInterviewConsent(application.id);
      const rubric = interviewRubricFor(application.id);
      const session: InterviewSession = {
        id: uuid(), application_id: application.id,
        schedule_proposal_id: (args.schedule_proposal_id as string | null) ?? null,
        rubric_json: JSON.stringify(rubric), status: "scheduled",
        transcript_document_id: null, transcript_sha256: null,
        guide_json: "[]", evidence_json: "[]",
        summary_ai: null, summary_final: null, summary_confirmed_by: null, summary_confirmed_at: null,
        created_by: state.session?.operator_id ?? "mock-operator", created_at: now(),
      };
      state.interviews.unshift(session);
      return session as T;
    }
    case "list_interview_sessions": {
      requireSession();
      return state.interviews
        .filter((item) => item.application_id === String(args.application_id))
        .map(interviewView) as T;
    }
    case "generate_interview_guide": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      requireInterviewConsent(session.application_id);
      if (session.status === "debrief_confirmed") throw { code: "E_INTERVIEW_CLOSED", message: "a confirmed debrief cannot be rewritten" };
      const rubric = JSON.parse(session.rubric_json) as Rubric;
      const evaluation = state.evaluations.find((item) => item.application_id === session.application_id);
      const questions: InterviewQuestion[] = rubric.dimensions.map((dimension) => {
        const evidence = evaluation?.evidence.find((item) => item.dimension === dimension.key);
        const score = evaluation?.dimension_scores[dimension.key];
        return {
          key: `q-${dimension.key}`,
          dimension_key: dimension.key,
          question: evidence && score !== undefined && score < 6000
            ? `Walk me through a time you demonstrated ${dimension.label} — your CV says: "${evidence.quote.slice(0, 140)}". What did you personally do?`
            : `Give me a concrete example of your work in ${dimension.label.toLowerCase()} and how you handled the hard parts.`,
          basis_quote: evidence ? evidence.quote : null,
        };
      });
      session.guide_json = JSON.stringify(questions);
      if (session.status === "scheduled") session.status = "in_progress";
      return interviewView(session) as T;
    }
    case "confirm_interview_guide": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      const questions = args.questions as InterviewQuestion[];
      if (!questions?.length) throw { code: "E_INTERVIEW_GUIDE_SIZE", message: "a guide needs at least one question" };
      session.guide_json = JSON.stringify(questions);
      if (session.status === "scheduled") session.status = "in_progress";
      return interviewView(session) as T;
    }
    case "save_interview_transcript": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      requireInterviewConsent(session.application_id);
      if (!args.consent_attested) throw { code: "E_INTERVIEW_RECORDING_CONSENT", message: "confirm the candidate consented to recording/notes first" };
      const text = String(args.transcript ?? "").trim();
      if (text.length < 20) throw { code: "E_INTERVIEW_TRANSCRIPT_SHORT", message: "a transcript needs at least 20 characters" };
      session.transcript_document_id = uuid();
      session.transcript_sha256 = "mock-hash";
      state.interviewTranscripts[session.id] = text;
      session.evidence_json = "[]";
      if (session.status === "scheduled") session.status = "in_progress";
      return interviewView(session) as T;
    }
    case "read_interview_transcript": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      const text = state.interviewTranscripts[session.id];
      if (!text) throw { code: "E_INTERVIEW_NO_TRANSCRIPT", message: "no transcript saved yet" };
      return text as T;
    }
    case "extract_interview_evidence": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      requireInterviewConsent(session.application_id);
      const transcript = state.interviewTranscripts[session.id] ?? "";
      if (!transcript) throw { code: "E_INTERVIEW_NO_TRANSCRIPT", message: "save a transcript before extracting evidence" };
      if (!state.provider) throw { code: "E_PROVIDER_NOT_CONFIGURED", message: "configure a provider before AI evidence extraction, or paste quotes manually" };
      const rubric = JSON.parse(session.rubric_json) as Rubric;
      const items = rubric.dimensions.map((dimension) => {
        const sentence = transcript.split(/[\n.]/).map((s) => s.trim()).find((s) => s.length >= 20);
        return sentence ? { dimension_key: dimension.key, span_index: 0, quote: sentence, ai_extracted: true } : null;
      }).filter(Boolean);
      session.evidence_json = JSON.stringify(items);
      return interviewView(session) as T;
    }
    case "save_interview_scorecard": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      requireInterviewConsent(session.application_id);
      if (session.status === "debrief_confirmed") throw { code: "E_INTERVIEW_CLOSED", message: "a confirmed debrief cannot be rewritten" };
      const ratings = args.ratings as ScorecardRating[];
      const rubric = JSON.parse(session.rubric_json) as Rubric;
      const transcript = state.interviewTranscripts[session.id] ?? "";
      for (const rating of ratings) {
        if (rating.rating < 1 || rating.rating > 5) throw { code: "E_SCORECARD_RATING", message: "ratings are 1 to 5" };
        if (!rubric.dimensions.some((d) => d.key === rating.dimension_key)) throw { code: "E_SCORECARD_DIMENSION_UNKNOWN", message: `unknown dimension ${rating.dimension_key}` };
        for (const item of rating.evidence ?? []) {
          if (transcript && !transcript.includes(item.quote.trim())) {
            throw { code: "E_INTERVIEW_EVIDENCE_QUOTE", message: "an evidence quote was not found verbatim in the transcript" };
          }
        }
      }
      if (args.submit) {
        for (const dimension of rubric.dimensions) {
          if (!ratings.some((r) => r.dimension_key === dimension.key)) {
            throw { code: "E_SCORECARD_INCOMPLETE", message: `dimension ${dimension.key} has no rating` };
          }
        }
      }
      const operatorId = state.session?.operator_id ?? "mock-operator";
      if (args.submit) {
        for (const card of state.interviewScorecards) {
          if (card.session_id === session.id && card.operator_id === operatorId && card.status === "submitted") card.status = "superseded";
        }
      }
      const card: InterviewScorecard = {
        id: uuid(), session_id: session.id, operator_id: operatorId,
        status: args.submit ? "submitted" : "draft", ratings,
        created_at: now(), submitted_at: args.submit ? now() : null,
      };
      state.interviewScorecards.unshift(card);
      if (args.submit && session.status !== "submitted") session.status = "awaiting_ratings";
      return interviewView(session) as T;
    }
    case "submit_interview": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      if (session.status !== "awaiting_ratings") throw { code: "E_INTERVIEW_STATE", message: "submit at least one scorecard first" };
      session.status = "submitted";
      return interviewView(session) as T;
    }
    case "draft_interview_summary": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      requireInterviewConsent(session.application_id);
      if (session.status !== "submitted") throw { code: "E_INTERVIEW_STATE", message: "submit the interview before drafting a summary" };
      const view = interviewView(session);
      const rubric = JSON.parse(session.rubric_json) as Rubric;
      const lines = rubric.dimensions.map((dimension) => {
        const mean = view.aggregate.dimension_mean_centi[dimension.key];
        return mean === undefined ? `- ${dimension.label}: not rated.` : `- ${dimension.label}: average ${(mean / 100).toFixed(2)}/5 across submitted scorecard(s).`;
      });
      if (view.aggregate.flags.length) lines.push(`Flags: ${view.aggregate.flags.join(", ")}.`);
      session.summary_ai = lines.join("\n");
      return interviewView(session) as T;
    }
    case "confirm_interview_summary": {
      requireSession();
      const session = requireInterviewSession(String(args.session_id));
      const text = String(args.final_text ?? "").trim();
      if (text.length < 20) throw { code: "E_INTERVIEW_SUMMARY", message: "the confirmed summary needs at least 20 characters" };
      if (session.status !== "submitted") throw { code: "E_INTERVIEW_STATE", message: "only a submitted interview can be debrief-confirmed" };
      session.summary_final = text;
      session.summary_confirmed_by = state.session?.operator_id ?? "mock-operator";
      session.summary_confirmed_at = now();
      session.status = "debrief_confirmed";
      return interviewView(session) as T;
    }
    case "evaluation_for": {
      requireSession();
      return (state.evaluations.find((item) => item.application_id === String(args.application_id)) ??
        null) as T;
    }
    case "rate_tables":
      requireSession();
      return state.rateTables as T;
    case "statutory_reviews":
      requireSession();
      return [] as T;
    case "rate_table_review_status":
      requireSession();
      return [] as T;
    case "thr_policy_review_status":
      requireSession();
      // Mirrors production: unreviewed until a named review is recorded
      // through StatutoryReview (record_statutory_review below).
      return {
        subject_kind: "policy",
        subject_id: "thr_pph21",
        label: "THR PPh 21 policy",
        content_hash: "0".repeat(64),
        verified: state.thrPolicyReviewed,
        reviewed: state.thrPolicyReviewed,
        reviewer_name: state.thrPolicyReviewed ? "Demo fixture reviewer" : null,
        reviewed_on: state.thrPolicyReviewed ? now().slice(0, 10) : null,
        detail: state.thrPolicyReviewed ? "demo fixture review recorded in preview" : "no named review recorded yet",
      } as T;
    case "record_statutory_review": {
      requireSession();
      const input = args.input as {
        subject_kind: string;
        subject_id: string;
        scope: string;
        reviewer_name: string;
        reviewer_firm: string | null;
        reviewer_reference: string;
        reviewed_on: string;
        note: string | null;
      };
      if (input.subject_id === "thr_pph21") state.thrPolicyReviewed = true;
      return {
        id: `SR-${crypto.randomUUID()}`,
        ...input,
        content_hash: "0".repeat(64),
        created_at: now(),
        operator_id: "mock-operator",
      } as T;
    }
    case "export_statutory_packet": {
      requireSession();
      const path = String(args.path);
      return {
        xlsx_path: path,
        json_path: path.replace(/\.xlsx$/, "") + ".json",
        packet_hash: "0".repeat(64),
        xlsx_bytes: 4096,
        json_bytes: 2048,
      } as T;
    }
    case "export_annual_reconciliation": {
      requireSession();
      return {
        path: String(args.path),
        report_hash: "0".repeat(64),
        bytes: 4096,
      } as T;
    }
    case "list_leave_requests": {
      requireSession();
      const employeeId = args.employee_id ? String(args.employee_id) : null;
      const status = args.status ? String(args.status) : null;
      const fromDate = args.from_date ? String(args.from_date) : null;
      const toDate = args.to_date ? String(args.to_date) : null;
      return state.leaveRequests.filter(
        (item) =>
          (!employeeId || item.employee_id === employeeId) &&
          (!status || item.status === status) &&
          (!fromDate || item.end_date >= fromDate) &&
          (!toDate || item.start_date <= toDate),
      ) as T;
    }
    case "leave_balances":
      requireSession();
      return state.balances.filter((item) => item.year === Number(args.year)) as T;
    case "list_operators":
      requireSession();
      return [
        {
          id: "mock-operator",
          username: "rina",
          display_name: "Rina",
          role: "hr_operator",
          active: true,
          created_at: now(),
        },
      ] as T;
    case "create_operator": {
      requireSession();
      if (String(args.current_password ?? "").length < 1) throw { code: "E_REAUTH_REQUIRED", message: "Current password required" };
      return {
        id: `mock-operator-${Date.now()}`,
        username: String(args.username ?? ""),
        display_name: String(args.display_name ?? ""),
        role: String(args.role ?? "hr_operator"),
        active: true,
        created_at: now(),
      } as T;
    }
    case "set_operator_role": {
      requireSession();
      return {
        id: String(args.operator_id),
        username: "operator",
        display_name: "Operator",
        role: String(args.role ?? "hr_operator"),
        active: true,
        created_at: now(),
      } as T;
    }
    case "disable_operator":
      requireSession();
      return {
        id: String(args.operator_id),
        username: "operator",
        display_name: "Operator",
        role: "hr_operator",
        active: false,
        created_at: now(),
      } as T;
    case "enable_operator":
      requireSession();
      return {
        id: String(args.operator_id),
        username: "operator",
        display_name: "Operator",
        role: "hr_operator",
        active: true,
        created_at: now(),
      } as T;
    case "remove_operator_vault_wrap":
      requireSession();
      if (String(args.current_password ?? "").length < 1) {
        throw { code: "E_REAUTH_REQUIRED", message: "Password required" };
      }
      return undefined as T;
    case "list_review_cycles":
      requireSession();
      return [...state.reviewCycles] as T;
    case "create_review_cycle": {
      requireSession();
      const cycle: ReviewCycle = {
        id: uuid(),
        name: String(args.name),
        status: "draft",
        starts_on: String(args.starts_on),
        ends_on: String(args.ends_on),
        created_at: now(),
      };
      state.reviewCycles.unshift(cycle);
      return cycle as T;
    }
    case "set_review_cycle_status": {
      requireSession();
      const cycle = state.reviewCycles.find((item) => item.id === String(args.cycle_id));
      if (!cycle) throw { code: "E_NOT_FOUND", message: "Review cycle not found" };
      cycle.status = args.activate ? "active" : "closed";
      return cycle as T;
    }
    case "list_review_assignments": {
      requireSession();
      return state.reviewAssignments.filter(
        (assignment) => !args.cycle_id || assignment.cycle_id === String(args.cycle_id),
      ) as T;
    }
    case "create_review_assignment": {
      requireSession();
      const employee = findEmployee(String(args.employee_id));
      const assignment: ReviewAssignment = {
        id: uuid(),
        cycle_id: String(args.cycle_id),
        employee_id: employee.id,
        reviewer_name: String(args.reviewer_name),
        reviewer_email: null,
        status: "pending",
        form: (args.form as ReviewAssignment["form"]) ?? {
          questions: [
            { key: "outcomes", prompt: "What outcomes did this person deliver?", kind: "text", required: true },
            { key: "collaboration", prompt: "How effectively did they collaborate?", kind: "rating", required: true },
          ],
        },
        response: null,
        created_at: now(),
        sent_at: null,
        submitted_at: null,
      };
      state.reviewAssignments.push(assignment);
      return assignment as T;
    }
    case "send_review_assignment": {
      requireSession();
      const assignment = state.reviewAssignments.find((item) => item.id === String(args.assignment_id));
      if (!assignment) throw { code: "E_NOT_FOUND", message: "Review assignment not found" };
      assignment.status = "sent";
      assignment.sent_at = now();
      return assignment as T;
    }
    case "submit_review_response": {
      requireSession();
      const assignment = state.reviewAssignments.find((item) => item.id === String(args.assignment_id));
      if (!assignment) throw { code: "E_NOT_FOUND", message: "Review assignment not found" };
      assignment.status = "submitted";
      assignment.submitted_at = now();
      assignment.response = args.answers as ReviewAssignment["response"];
      return assignment as T;
    }
    case "summarize_review": {
      requireSession();
      const assignment = state.reviewAssignments.find((item) => item.id === String(args.assignment_id));
      if (!assignment) throw { code: "E_NOT_FOUND", message: "Review assignment not found" };
      assignment.status = "summarized";
      return assignment as T;
    }
    case "list_goals":
      requireSession();
      return state.goals.filter((goal) => !args.employee_id || goal.employee_id === String(args.employee_id)) as T;
    case "create_goal": {
      requireSession();
      const goal: Goal = {
        id: uuid(),
        employee_id: String(args.employee_id),
        title: String(args.title),
        status: "active",
        due_on: null,
        progress_bp: 0,
        created_at: now(),
      };
      state.goals.push(goal);
      return goal as T;
    }
    case "update_goal_progress": {
      requireSession();
      const goal = state.goals.find((item) => item.id === String(args.goal_id));
      if (!goal) throw { code: "E_NOT_FOUND", message: "Goal not found" };
      goal.progress_bp = Number(args.progress_bp);
      goal.status = goal.progress_bp >= 10000 ? "completed" : "active";
      return goal as T;
    }
    case "start_offboarding": {
      requireSession();
      const employee = findEmployee(String(args.employee_id));
      const plan: OffboardingPlan = {
        id: uuid(),
        employee_id: employee.id,
        last_day: String(args.last_day),
        status: "in_progress",
        steps: [
          ["handover", "Hand over projects and documents", "Manager"],
          ["assets", "Return laptop, badges, and equipment", "IT"],
          ["access", "Revoke accounts and access", "IT"],
          ["exit", "Run the exit interview", "HR"],
          ["final_pay", "Prepare the final payroll run", "HR"],
        ].map(([key, title, owner]) => ({
          key,
          title,
          owner,
          required: true,
          status: "pending" as const,
          completed_at: null,
          completed_by: null,
          notes: null,
        })),
        final_pay_run_id: null,
        created_at: now(),
        completed_at: null,
      };
      state.offboarding[employee.id] = plan;
      return plan as T;
    }
    case "offboarding_for":
      requireSession();
      return (state.offboarding[String(args.employee_id)] ?? null) as T;
    case "complete_offboarding_step": {
      requireSession();
      const plan = state.offboarding[String(args.employee_id)];
      if (!plan) throw { code: "E_NOT_FOUND", message: "Offboarding plan not found" };
      const step = plan.steps.find((item) => item.key === String(args.step_key));
      if (!step) throw { code: "E_NOT_FOUND", message: "Step not found" };
      step.status = "done";
      step.completed_at = now();
      step.completed_by = "Rina";
      return plan as T;
    }
    case "record_offboarding_final_pay": {
      requireSession();
      const plan = state.offboarding[String(args.employee_id)];
      if (!plan) throw { code: "E_NOT_FOUND", message: "Offboarding plan not found" };
      plan.final_pay_run_id = String(args.run_id);
      return plan as T;
    }
    case "finish_offboarding": {
      requireSession();
      const plan = state.offboarding[String(args.employee_id)];
      if (!plan) throw { code: "E_NOT_FOUND", message: "Offboarding plan not found" };
      if (!plan.final_pay_run_id) {
        throw { code: "E_FINAL_PAY_REQUIRED", message: "Record the final payroll run first" };
      }
      plan.status = "completed";
      plan.completed_at = now();
      return plan as T;
    }
    case "list_document_requests":
      requireSession();
      return state.documentRequests.filter(
        (request) => !args.employee_id || request.employee_id === String(args.employee_id),
      ) as T;
    case "create_document_request": {
      requireSession();
      const request: DocumentRequest = {
        id: uuid(),
        employee_id: String(args.employee_id),
        document_type: String(args.document_type),
        status: "requested",
        requested_at: now(),
        due_on: (args.due_on as string) ?? null,
        document_id: null,
        note: null,
      };
      state.documentRequests.push(request);
      return request as T;
    }
    case "attach_document_request": {
      requireSession();
      const request = state.documentRequests.find((item) => item.id === args.request_id);
      if (!request) throw { code: "E_NOT_FOUND", message: "Request not found" };
      request.status = "uploaded";
      request.document_id = String(args.document_id);
      return request as T;
    }
    case "reject_document_request": {
      requireSession();
      const request = state.documentRequests.find((item) => item.id === args.request_id);
      if (!request) throw { code: "E_NOT_FOUND", message: "Request not found" };
      request.status = "rejected";
      request.note = String(args.reason);
      return request as T;
    }
    case "verify_document_request": {
      requireSession();
      const request = state.documentRequests.find((item) => item.id === String(args.request_id));
      if (!request) throw { code: "E_NOT_FOUND", message: "Document request not found" };
      request.status = "verified";
      return request as T;
    }
    case "delete_document": {
      requireSession();
      if (String(args.reason ?? "").trim().length < 5) {
        throw { code: "E_DOCUMENT_DELETE_REASON", message: "A reason of at least 5 characters is required" };
      }
      const id = String(args.document_id);
      const existing = state.documents.find((item) => item.id === id);
      if (!existing) throw { code: "E_NOT_FOUND", message: "Document not found" };
      state.documents = state.documents.filter((item) => item.id !== id);
      const owner = state.candidates.find((item) => item.id === existing.owner_id);
      if (owner) owner.document_ids = owner.document_ids.filter((docId) => docId !== id);
      state.audit.push(makeAudit(state.audit.length, "document.deleted", "document", existing.filename));
      return undefined as T;
    }
    case "upload_document": {
      requireSession();
      const document: Document = {
        id: uuid(),
        owner_type: String(args.owner_type) as Document["owner_type"],
        owner_id: String(args.owner_id),
        filename: String(args.filename),
        mime_type: String(args.mime_type),
        sha256: "e".repeat(64),
        size_bytes: Math.max(1, String(args.base64 ?? "").length),
        status: "pending",
        expires_on: args.expires_on ? String(args.expires_on) : null,
        uploaded_at: now(),
        verified_at: null,
        verified_by: null,
        rejection_reason: null,
        tags: [],
      };
      state.documents.unshift(document);
      if (typeof args.base64 === "string") mockDocumentBase64.set(document.id, args.base64);
      state.audit.push(makeAudit(state.audit.length, "document.uploaded", "document", document.filename));
      return document as T;
    }
    case "list_documents":
      requireSession();
      return state.documents.filter(
        (document) =>
          document.owner_type === String(args.owner_type) && document.owner_id === String(args.owner_id),
      ) as T;
    case "search_documents": {
      requireSession();
      const needle = String(args.query ?? "").trim().toLowerCase();
      const limit = Number(args.limit ?? 200);
      return state.documents
        .filter((doc) => !needle || doc.filename.toLowerCase().includes(needle))
        .slice(0, limit) as T;
    }
    case "read_document": {
      requireSession();
      const doc = state.documents.find((item) => item.id === String(args.document_id));
      if (!doc) throw { code: "E_NOT_FOUND", message: "Document not found" };
      const text = `HRAgents preview for ${doc.filename} (${doc.mime_type}, ${doc.size_bytes} bytes). Full binary preview renders in the packaged app; this browser preview shows metadata and the audit trail.`;
      const bytes = new TextEncoder().encode(text);
      let binary = "";
      bytes.forEach((byte) => (binary += String.fromCharCode(byte)));
      return { document: doc, base64: btoa(binary), size_bytes: bytes.length } as T;
    }
    case "verify_document": {
      requireSession();
      const doc = state.documents.find((item) => item.id === String(args.document_id));
      if (!doc) throw { code: "E_NOT_FOUND", message: "Document not found" };
      doc.status = "verified";
      doc.verified_at = now();
      doc.verified_by = "Rina";
      state.audit.push(makeAudit(state.audit.length, "document.verified", "document", doc.filename));
      return doc as T;
    }
    case "export_audit":
      requireSession();
      state.audit.push(
        makeAudit(state.audit.length, "audit.exported", "system", `${state.audit.length} entries`),
      );
      return 4096 as T;
    case "pick_open_file":
      requireSession();
      return String(args.default_name ?? "backup.hrbackup") as T;

    case "pick_save_file":
      requireSession();
      return String(args.default_name ?? "export") as T;

    case "propose_schedule": {
      requireSession();
      const slots = args.slots as InterviewSlot[];
      const proposal: ScheduleProposal = {
        id: uuid(),
        application_id: String(args.application_id),
        slots,
        status: "proposed",
        confirmed_index: null,
        created_at: now(),
        decided_at: null,
      };
      state.schedules.unshift(proposal);
      return proposal as T;
    }
    case "confirm_schedule": {
      requireSession();
      const proposal = state.schedules.find((item) => item.id === String(args.proposal_id));
      if (!proposal) throw { code: "E_NOT_FOUND", message: "Schedule proposal not found" };
      proposal.status = "confirmed";
      proposal.confirmed_index = Number(args.index);
      return proposal as T;
    }
    case "decline_schedule": {
      requireSession();
      const proposal = state.schedules.find((item) => item.id === String(args.proposal_id));
      if (!proposal) throw { code: "E_NOT_FOUND", message: "Schedule proposal not found" };
      proposal.status = "declined";
      return proposal as T;
    }
    case "list_schedule_proposals":
      requireSession();
      return state.schedules.filter(
        (item) => !args.application_id || item.application_id === String(args.application_id),
      ) as T;
    case "create_offer": {
      requireSession();
      const offer: Offer = {
        id: uuid(),
        application_id: String(args.application_id),
        position_title: String(args.position_title),
        salary_sen: (args.salary_sen as number | null) ?? null,
        start_date: (args.start_date as string | null) ?? null,
        expires_on: (args.expires_on as string | null) ?? null,
        status: "draft",
        note: (args.note as string | null) ?? null,
        letter_document_id: null,
        signature_name: null,
        signature_hash: null,
        signed_at: null,
        created_at: now(),
        decided_at: null,
      };
      state.offers.unshift(offer);
      return offer as T;
    }
    case "approve_offer": {
      requireSession();
      const offer = state.offers.find((item) => item.id === String(args.offer_id));
      if (!offer) throw { code: "E_NOT_FOUND", message: "Offer not found" };
      offer.status = "approved";
      return offer as T;
    }
    case "send_offer": {
      requireSession();
      const offer = state.offers.find((item) => item.id === String(args.offer_id));
      if (!offer) throw { code: "E_NOT_FOUND", message: "Offer not found" };
      offer.status = "sent";
      return offer as T;
    }
    case "onboard_accepted_offer": {
      requireSession();
      const offer = state.offers.find((item) => item.id === args.offer_id);
      if (!offer) throw { code: "E_NOT_FOUND", message: "Offer not found" };
      const candidate = state.candidates[0];
      return {
        id: "mock-employee-from-offer",
        employee_no: "E-OFFER1",
        full_name: candidate?.full_name ?? "New hire",
        preferred_name: null,
        email: candidate?.email ?? null,
        phone: null,
        job_title: "New role",
        org_unit: "Product",
        manager_id: null,
        status: "active",
        hire_date: "2026-01-01",
        end_date: null,
        birth_date: null,
        ptkp_status: null,
        dependents: 0,
        jkk_risk_class: 1,
        npwp: null,
        bank_name: null,
        bank_account: null,
        bpjs_kesehatan_no: null,
        bpjs_ketenagakerjaan_no: null,
        created_at: now(),
        updated_at: now(),
        version: 1,
      } as T;
    }
    case "decline_offer": {
      requireSession();
      const offer = state.offers.find((item) => item.id === String(args.offer_id));
      if (!offer) throw { code: "E_NOT_FOUND", message: "Offer not found" };
      offer.status = "declined";
      offer.note = String(args.reason ?? "");
      return offer as T;
    }
    case "list_offers":
      requireSession();
      return state.offers.filter(
        (item) => !args.application_id || item.application_id === String(args.application_id),
      ) as T;
    case "draft_message": {
      requireSession();
      const message: CandidateMessage = {
        id: uuid(),
        candidate_id: String(args.candidate_id),
        application_id: (args.application_id as string | null) ?? null,
        kind: args.kind as MessageKind,
        channel: args.channel as MessageChannel,
        subject: (args.subject as string | null) ?? null,
        body: String(args.body),
        status: "draft",
        direction: "outbound",
        created_at: now(),
        sent_at: null,
      };
      state.messages.unshift(message);
      return message as T;
    }
    case "autofill_candidate_profile": {
      requireSession();
      const application = state.applications.find(
        (item) => item.id === String(args.application_id),
      );
      const found = state.candidates.find((item) => item.id === application?.candidate_id);
      if (!found) throw { code: "E_NOT_FOUND", message: "Candidate not found" };
      return found as T;
    }
    case "draft_dck_reminder": {
      requireSession();
      const application = state.applications.find(
        (item) => item.id === String(args.application_id),
      );
      const candidate = state.candidates.find((item) => item.id === application?.candidate_id);
      const message: CandidateMessage = {
        id: uuid(),
        candidate_id: candidate?.id ?? uuid(),
        application_id: application?.id ?? null,
        kind: "update",
        channel: args.channel as MessageChannel,
        subject: "Lengkapi data lamaran",
        body: `Halo ${candidate?.full_name ?? "Kandidat"}, untuk melengkapi data lamaran Anda, mohon lengkapi data yang belum terisi. Terima kasih.`,
        status: "draft",
        direction: "outbound",
        created_at: now(),
        sent_at: null,
      };
      state.messages.unshift(message);
      return message as T;
    }
    case "list_message_templates":
      requireSession();
      return [...state.messageTemplates] as T;
    case "save_message_template": {
      requireSession();
      const input = args.input as {
        id?: string | null;
        name: string;
        kind: MessageKind;
        channel: MessageChannel;
        subject?: string | null;
        body: string;
      };
      const existing = input.id
        ? state.messageTemplates.find((item) => item.id === input.id)
        : undefined;
      const template: MessageTemplate = existing
        ? {
            ...existing,
            name: input.name,
            kind: input.kind,
            channel: input.channel,
            subject: input.subject ?? null,
            body: input.body,
            updated_at: now(),
          }
        : {
            id: uuid(),
            name: input.name,
            kind: input.kind,
            channel: input.channel,
            subject: input.subject ?? null,
            body: input.body,
            created_at: now(),
            updated_at: now(),
          };
      if (existing) {
        state.messageTemplates = state.messageTemplates.map((item) =>
          item.id === template.id ? template : item,
        );
      } else {
        state.messageTemplates.unshift(template);
      }
      return template as T;
    }
    case "delete_message_template": {
      requireSession();
      const before = state.messageTemplates.length;
      state.messageTemplates = state.messageTemplates.filter(
        (item) => item.id !== String(args.template_id),
      );
      if (state.messageTemplates.length === before) {
        throw { code: "E_NOT_FOUND", message: "Message template not found." };
      }
      return undefined as T;
    }
    case "queue_message": {
      requireSession();
      const message = state.messages.find((item) => item.id === String(args.message_id));
      if (!message) throw { code: "E_NOT_FOUND", message: "Message not found" };
      message.status = "queued";
      return message as T;
    }
    case "mark_message_sent": {
      requireSession();
      const message = state.messages.find((item) => item.id === String(args.message_id));
      if (!message) throw { code: "E_NOT_FOUND", message: "Message not found" };
      message.status = "sent";
      message.sent_at = now();
      return message as T;
    }
    case "cancel_message": {
      requireSession();
      const message = state.messages.find((item) => item.id === String(args.message_id));
      if (!message) throw { code: "E_NOT_FOUND", message: "Message not found" };
      message.status = "cancelled";
      return message as T;
    }
    case "record_inbound_reply": {
      requireSession();
      const message: CandidateMessage = {
        id: uuid(),
        candidate_id: String(args.candidate_id),
        application_id: (args.application_id as string | null) ?? null,
        kind: "update",
        channel: "email",
        subject: null,
        body: String(args.body),
        status: "sent",
        direction: "inbound",
        created_at: now(),
        sent_at: now(),
      };
      state.messages.unshift(message);
      return message as T;
    }
    case "list_messages":
      requireSession();
      return state.messages.filter(
        (item) => !args.application_id || item.application_id === String(args.application_id),
      ) as T;
    case "generate_feedback": {
      requireSession();
      const application = state.applications.find((item) => item.id === String(args.application_id));
      const candidate = state.candidates.find((item) => item.id === application?.candidate_id);
      const evaluation = state.evaluations.find(
        (item) => item.application_id === String(args.application_id),
      );
      const report: FeedbackReport = {
        id: uuid(),
        application_id: String(args.application_id),
        candidate_name: candidate?.full_name ?? "Candidate",
        job_title: "Backend Engineer",
        summary: "Thank you for interviewing. Our review recognised your experience while noting continued growth as an area to develop.",
        strengths: evaluation
          ? Object.entries(evaluation.dimension_scores)
              .filter(([, score]) => score >= 7000)
              .map(([key]) => key.replaceAll("_", " "))
          : [],
        growth_areas: evaluation
          ? Object.entries(evaluation.dimension_scores)
              .filter(([, score]) => score < 6000)
              .map(([key]) => key.replaceAll("_", " "))
          : [],
        created_at: now(),
      };
      state.feedback = state.feedback.filter(
        (item) => item.application_id !== String(args.application_id),
      );
      state.feedback.push(report);
      return report as T;
    }
    case "feedback_for":
      requireSession();
      return (state.feedback.find((item) => item.application_id === String(args.application_id)) ??
        null) as T;

    case "seed_retention_policies":
      requireSession();
      return [...state.retentionPolicies] as T;
    case "list_retention_policies":
      requireSession();
      return [...state.retentionPolicies] as T;
    case "create_retention_policy": {
      requireSession();
      const input = args.input as {
        record_type: string;
        retention_months: number;
        action: RetentionPolicy["action"];
        legal_basis: string;
        active?: boolean;
      };
      const policy: RetentionPolicy = {
        id: `retention-${input.record_type}-${uuid()}`,
        record_type: input.record_type,
        retention_months: input.retention_months,
        action: input.action,
        legal_basis: input.legal_basis,
        active: input.active ?? true,
      };
      state.retentionPolicies.push(policy);
      return policy as T;
    }
    case "update_retention_policy": {
      requireSession();
      const input = args.input as {
        retention_months: number;
        action: RetentionPolicy["action"];
        legal_basis: string;
        active?: boolean;
      };
      const existing = state.retentionPolicies.find((item) => item.id === String(args.policy_id));
      if (!existing) throw { code: "E_NOT_FOUND", message: "Retention policy not found." };
      existing.retention_months = input.retention_months;
      existing.action = input.action;
      existing.legal_basis = input.legal_basis;
      existing.active = input.active ?? true;
      return { ...existing } as T;
    }
    case "create_retention_hold": {
      requireSession();
      const hold: RetentionHold = {
        id: uuid(),
        subject_type: String(args.subject_type) as RetentionHold["subject_type"],
        subject_id: String(args.subject_id),
        reason: String(args.reason),
        until: (args.until as string | null) ?? null,
        created_by: "mock-operator",
        created_at: now(),
      };
      state.retentionHolds.unshift(hold);
      return hold as T;
    }
    case "release_retention_hold":
      requireSession();
      state.retentionHolds = state.retentionHolds.filter((item) => item.id !== String(args.hold_id));
      return undefined as T;
    case "list_retention_holds":
      requireSession();
      return [...state.retentionHolds] as T;
    case "purge_retention":
      requireSession();
      if (String(args.password ?? "").length < 1) throw { code: "E_REAUTH_REQUIRED", message: "Password required" };
      state.candidates = [];
      return [] as T;
    case "retention_sweep": {
      requireSession();
      const today = String(args.today ?? new Date().toISOString().slice(0, 10));
      const policy = state.retentionPolicies.find((item) => item.record_type === "candidate");
      if (!policy) return [] as T;
      const cutoff = new Date(today);
      cutoff.setMonth(cutoff.getMonth() - policy.retention_months);
      const items: RetentionDueItem[] = state.candidates
        .filter((candidate) => new Date(candidate.created_at) <= cutoff)
        .map((candidate) => ({
          record_type: "candidate",
          subject_type: "candidate",
          subject_id: candidate.id,
          subject_name: candidate.full_name,
          record_created: candidate.created_at.slice(0, 10),
          due_on: today,
          action: policy.action,
          blocked_by_hold: state.retentionHolds.some(
            (hold) => hold.subject_id === candidate.id,
          ),
        }));
      const employee = state.employees[0];
      const employeePolicy = state.retentionPolicies.find((item) => item.record_type === "employee_contact");
      if (employee && employeePolicy) {
        items.push({
          record_type: "employee_contact",
          subject_type: "employee",
          subject_id: employee.id,
          subject_name: employee.full_name,
          record_created: employee.hire_date,
          due_on: today,
          action: employeePolicy.action,
          blocked_by_hold: state.retentionHolds.some((hold) => hold.subject_id === employee.id),
        });
      }
      return items as T;
    }
    case "employee_retention_preview": {
      requireSession();
      const employee = state.employees.find((item) => item.id === String(args.employee_id));
      if (!employee) throw { code: "E_NOT_FOUND", message: "Employee not found" };
      const held = state.retentionHolds.some((hold) => hold.subject_id === employee.id);
      const eligible = employee.status === "exited" && !held;
      const blockReasons = [
        ...(employee.status === "exited" ? [] : ["Employee is not exited"]),
        ...(held ? ["Retention hold active"] : []),
      ];
      return {
        employee_id: employee.id,
        employee_no: employee.employee_no,
        employee_name: employee.full_name,
        end_date: employee.end_date,
        eligible,
        block_reasons: blockReasons,
        documents: 1,
        payroll_runs: 1,
        audit_entries: 3,
        residual_pii: [
          "Signed payroll snapshots retain the employee name and amounts.",
          "The append-only audit chain may retain names in historical payloads.",
        ],
      } as EmployeeRetentionPreview as T;
    }
    case "anonymize_employee":
    case "archive_and_anonymize_employee": {
      requireSession();
      const input = args.input as { employee_id: string; confirmation: string; reason: string };
      const employee = state.employees.find((item) => item.id === input.employee_id);
      if (!employee) throw { code: "E_NOT_FOUND", message: "Employee not found" };
      if (input.confirmation !== employee.employee_no) throw { code: "E_RETENTION_CONFIRMATION", message: "Employee number mismatch" };
      employee.full_name = `Anonymized employee ${employee.id.slice(0, 8)}`;
      employee.preferred_name = null;
      employee.email = null;
      employee.phone = null;
      employee.birth_date = null;
      employee.npwp = null;
      employee.bank_name = null;
      employee.bank_account = null;
      employee.bpjs_kesehatan_no = null;
      employee.bpjs_ketenagakerjaan_no = null;
      employee.status = "exited";
      const isArchive = typeof (args.input as { path?: unknown }).path === "string";
      const archive: EmployeeArchiveRecord | null = isArchive
        ? {
            id: uuid(),
            employee_id: employee.id,
            archive_name: "employee.hrarchive",
            archive_sha256: "0".repeat(64),
            format_version: "hragents.employee-archive.v1",
            created_at: now(),
            operator_id: "mock-operator",
          }
        : null;
      return {
        employee,
        archive,
        documents_queued: 1,
        residual_pii: ["Signed payroll and audit history are retained."],
      } as EmployeeRetentionResult as T;
    }
    case "employee_archives":
      requireSession();
      return [] as T;
    case "verify_employee_archive":
      requireSession();
      return {
        employee_id: "E-mock",
        employee_name: "Archived employee",
        created_at: now(),
        documents: 1,
        payroll_runs: 1,
        audit_entries: 3,
        manifest_hash: "0".repeat(64),
      } as T;
    case "create_erasure_request": {
      requireSession();
      const request: ErasureRequest = {
        id: uuid(),
        subject_type: String(args.subject_type) as ErasureRequest["subject_type"],
        subject_id: String(args.subject_id),
        reason: String(args.reason),
        status: "pending",
        requested_at: now(),
        decided_by: null,
        decided_at: null,
        executed_at: null,
        retained: [],
      };
      state.erasureRequests.unshift(request);
      return request as T;
    }
    case "approve_erasure": {
      requireSession();
      const request = state.erasureRequests.find((item) => item.id === String(args.request_id));
      if (!request) throw { code: "E_NOT_FOUND", message: "Erasure request not found" };
      request.status = "approved";
      request.decided_by = "mock-operator";
      request.decided_at = now();
      return request as T;
    }
    case "reject_erasure": {
      requireSession();
      const request = state.erasureRequests.find((item) => item.id === String(args.request_id));
      if (!request) throw { code: "E_NOT_FOUND", message: "Erasure request not found" };
      request.status = "rejected";
      request.decided_by = "mock-operator";
      request.decided_at = now();
      return request as T;
    }
    case "execute_erasure": {
      requireSession();
      const request = state.erasureRequests.find((item) => item.id === String(args.request_id));
      if (!request) throw { code: "E_NOT_FOUND", message: "Erasure request not found" };
      const blocked = state.retentionHolds.some((hold) => hold.subject_id === request.subject_id);
      if (blocked) throw { code: "E_RETENTION_HOLD", message: "A retention hold blocks erasure" };
      request.status = "completed";
      request.executed_at = now();
      request.retained = ["audit_log", "payroll_runs"];
      if (request.subject_type === "candidate") {
        state.candidates = state.candidates.filter((item) => item.id !== request.subject_id);
        state.applications = state.applications.filter((item) => item.candidate_id !== request.subject_id);
      }
      return request as T;
    }
    case "list_erasure_requests":
      requireSession();
      return [...state.erasureRequests] as T;
    case "erasure_blockers":
      requireSession();
      return state.retentionHolds.filter((hold) => hold.subject_id === String(args.subject_id)) as T;
    case "grant_consent": {
      requireSession();
      const consent: ConsentRecord = {
        id: uuid(),
        subject_type: String(args.subject_type) as ConsentRecord["subject_type"],
        subject_id: String(args.subject_id),
        purpose: String(args.purpose),
        state: "granted",
        source: String(args.source),
        granted_at: now(),
        withdrawn_at: null,
        expires_on: null,
        note: null,
      };
      const candidate = state.candidates.find((item) => item.id === String(args.subject_id));
      if (candidate) candidate.consent = "granted";
      return consent as T;
    }
    case "withdraw_consent": {
      requireSession();
      const candidate = state.candidates.find((item) => item.id === String(args.subject_id));
      if (candidate) candidate.consent = "withdrawn";
      const consent: ConsentRecord = {
        id: uuid(),
        subject_type: String(args.subject_type) as ConsentRecord["subject_type"],
        subject_id: String(args.subject_id),
        purpose: "recruitment",
        state: "withdrawn",
        source: "operator",
        granted_at: null,
        withdrawn_at: now(),
        expires_on: null,
        note: String(args.reason),
      };
      return consent as T;
    }
    case "consent_for": {
      requireSession();
      const candidate = state.candidates.find((item) => item.id === String(args.subject_id));
      if (!candidate) return null as T;
      const consent: ConsentRecord = {
        id: "consent-mock",
        subject_type: String(args.subject_type) as ConsentRecord["subject_type"],
        subject_id: String(args.subject_id),
        purpose: "recruitment",
        state: candidate.consent,
        source: "application form",
        granted_at: now(),
        withdrawn_at: null,
        expires_on: null,
        note: null,
      };
      return consent as T;
    }
    case "report_breach": {
      requireSession();
      const breach: BreachIncident = {
        id: uuid(),
        title: String(args.title),
        description: String(args.description),
        severity: args.severity as BreachIncident["severity"],
        status: "open",
        discovered_at: now(),
        contained_at: null,
        notified_at: null,
        steps: [],
        owner: "mock-operator",
      };
      state.breaches.unshift(breach);
      return breach as T;
    }
    case "contain_breach": {
      requireSession();
      const breach = state.breaches.find((item) => item.id === String(args.breach_id));
      if (!breach) throw { code: "E_NOT_FOUND", message: "Breach not found" };
      breach.status = "contained";
      breach.contained_at = now();
      breach.steps.push(String(args.step));
      return breach as T;
    }
    case "mark_breach_notified": {
      requireSession();
      const breach = state.breaches.find((item) => item.id === String(args.breach_id));
      if (!breach) throw { code: "E_NOT_FOUND", message: "Breach not found" };
      breach.status = "notified";
      breach.notified_at = now();
      return breach as T;
    }
    case "close_breach": {
      requireSession();
      const breach = state.breaches.find((item) => item.id === String(args.breach_id));
      if (!breach) throw { code: "E_NOT_FOUND", message: "Breach not found" };
      breach.status = "closed";
      return breach as T;
    }
    case "list_breaches":
      requireSession();
      return [...state.breaches] as T;
    case "create_leave_type": {
      requireSession();
      const leaveType: LeaveType = {
        id: uuid(),
        name: String(args.name),
        annual_quota_x2: Number(args.days) * 2,
        carry_over_max_x2: 0,
        requires_attachment: false,
        active: true,
        paid: true,
      };
      state.leaveTypes.push(leaveType);
      return leaveType as T;
    }
    case "list_leave_types":
      requireSession();
      return [...state.leaveTypes] as T;
    case "public_holidays":
      requireSession();
      return [] as T;
    case "add_public_holiday": {
      requireSession();
      return { date: String(args.date), name: String(args.name) } as T;
    }
    case "remove_public_holiday":
      requireSession();
      return true as T;
    case "payroll_preview_drafts":
      requireSession();
      return {} as T;
    case "save_payroll_preview_drafts":
      requireSession();
      return undefined as T;
    case "payroll_preview": {
      requireSession();
      const period = String(args.period);
      const employee = state.employees[0];
      if (!employee) throw { code: "E_PAYROLL_EMPTY", message: "No employees" };
      return {
        period,
        kind: (args.kind as string) ?? "monthly",
        incomplete: [],
        lines: [
          {
            input: {
              employee_id: employee.id,
              employee_name: employee.full_name,
              base_salary: 10_000_000_00,
              fixed_allowances: 2_000_000_00,
              variable_allowances: 0,
              overtime_minutes: 0,
              absence_days: 0,
              absence_half_days: 0,
              working_days: 20,
              bonus: 0,
              other_deductions: 0,
              loan_deduction: 0,
              service_months: 30,
              thr_absence_proration: false,
              severance_pay: 0,
              unused_leave_days_x2: 0,
              leave_payout_per_day: 0,
              note: null,
            },
            employee_no: employee.employee_no,
            job_title: employee.job_title,
            working_days: 20,
            eligible_workdays: 20,
            non_employed_workdays: 0,
            present_days: 0,
            paid_leave_x2: 0,
            unpaid_leave_x2: 0,
            missing_checkin_x2: 40,
            proposed_absence_x2: 40,
            proposed_overtime_minutes: 0,
            requires_confirmation: true,
            anomalies: ["20 day(s) have no check-in and no approved leave; confirm before deducting"],
          },
        ],
        blocking: 1,
        requires_confirmation: true,
        thr_policy: "no_absence_proration",
        thr_policy_confirmed: true,
        thr_pph21_withhold: true,
        thr_pph21_confirmed: true,
        review_ready: true,
        reviews: [],
      } as T;
    }
    case "payroll_period_info":
      return {
        period: String(args.period),
        working_days: 20,
        holidays: [],
      } as T;
    case "set_thr_policy":
      requireSession();
      return undefined as T;
    case "set_thr_pph21_policy":
      requireSession();
      return undefined as T;
    case "set_leave_entitlement": {
      requireSession();
      const balance: LeaveBalance = {
        employee_id: String(args.employee_id),
        leave_type_id: String(args.leave_type_id),
        year: Number(args.year),
        entitled_x2: Number(args.days) * 2,
        adjustment_x2: 0,
        used_x2: 0,
        pending_x2: 0,
      };
      state.balances = state.balances.filter(
        (item) =>
          !(
            item.employee_id === balance.employee_id &&
            item.leave_type_id === balance.leave_type_id &&
            item.year === balance.year
          ),
      );
      state.balances.push(balance);
      return balance as T;
    }
    case "leave_workdays": {
      requireSession();
      const start = new Date(String(args.start));
      const end = new Date(String(args.end));
      if (Number.isNaN(start.getTime()) || Number.isNaN(end.getTime()) || end < start) {
        throw { code: "E_LEAVE_DATES", message: "end date cannot precede start date" };
      }
      let x2 = 0;
      for (const day = new Date(start); day <= end; day.setDate(day.getDate() + 1)) {
        const weekday = day.getDay();
        if (weekday !== 0 && weekday !== 6) x2 += 2;
      }
      if (args.half_day_start) x2 -= 1;
      if (args.half_day_end) x2 -= 1;
      return Math.max(0, x2) as T;
    }
    case "record_leave": {
      requireSession();
      const input = args.input as Record<string, unknown>;
      const balance = state.balances.find(
        (item) =>
          item.employee_id === String(input.employee_id) &&
          item.leave_type_id === String(input.leave_type_id) &&
          item.year === new Date(String(input.start_date)).getFullYear(),
      );
      if (!balance) throw { code: "E_NOT_FOUND", message: "No leave balance for this year" };
      const days = Number(input.days_x2);
      if (balance.entitled_x2 - balance.used_x2 - balance.pending_x2 < days) {
        throw { code: "E_INSUFFICIENT_BALANCE", message: "Not enough leave available" };
      }
      const request: LeaveRequest = {
        id: uuid(),
        employee_id: String(input.employee_id),
        leave_type_id: String(input.leave_type_id),
        start_date: String(input.start_date),
        end_date: String(input.end_date),
        days_x2: days,
        half_day_start: Boolean(input.half_day_start),
        half_day_end: Boolean(input.half_day_end),
        reason: String(input.reason),
        status: "pending",
        recorded_by: "mock-operator",
        decided_by: null,
        decided_at: null,
        decision_note: null,
        attachment_document_id: null,
        created_at: now(),
      };
      balance.pending_x2 += days;
      state.leaveRequests.push(request);
      state.audit.push(makeAudit(state.audit.length, "leave.recorded", "leave_request", request.reason));
      return { request, balance } as LeaveView as T;
    }
    case "decide_leave": {
      requireSession();
      const request = state.leaveRequests.find((item) => item.id === String(args.request_id));
      if (!request) throw { code: "E_NOT_FOUND", message: "Leave request not found" };
      const balance = state.balances.find(
        (item) => item.employee_id === request.employee_id && item.leave_type_id === request.leave_type_id,
      );
      if (!balance) throw { code: "E_NOT_FOUND", message: "Leave balance not found" };
      const approve = Boolean(args.approve);
      balance.pending_x2 -= request.days_x2;
      if (approve) balance.used_x2 += request.days_x2;
      request.status = approve ? "approved" : "rejected";
      request.decided_by = "mock-operator";
      request.decided_at = now();
      request.decision_note = String(args.note ?? "");
      state.audit.push(
        makeAudit(
          state.audit.length,
          approve ? "leave.approved" : "leave.rejected",
          "leave_request",
          request.reason,
        ),
      );
      return { request, balance } as LeaveView as T;
    }
    case "cancel_leave": {
      requireSession();
      const request = state.leaveRequests.find((item) => item.id === String(args.request_id));
      if (!request) throw { code: "E_NOT_FOUND", message: "Leave request not found" };
      if (request.status !== "approved") throw { code: "E_LEAVE_NOT_APPROVED", message: "Only an approved request can be cancelled" };
      const balance = state.balances.find(
        (item) => item.employee_id === request.employee_id && item.leave_type_id === request.leave_type_id,
      );
      if (!balance) throw { code: "E_NOT_FOUND", message: "Leave balance not found" };
      balance.used_x2 -= request.days_x2;
      request.status = "cancelled";
      request.decided_by = "mock-operator";
      request.decided_at = now();
      request.decision_note = String(args.reason ?? "");
      state.audit.push(makeAudit(state.audit.length, "leave.cancelled", "leave_request", request.reason));
      return { request, balance } as LeaveView as T;
    }
    case "seed_demo_rate_tables":
      requireSession();
      state.ratesSeeded = true;
      if (state.rateTables.length === 0) {
        state.rateTables = [
          "bpjs_kesehatan",
          "bpjs_ketenagakerjaan_jht",
          "bpjs_ketenagakerjaan_jp",
          "bpjs_jkk",
          "bpjs_jkm",
          "pph21_ter",
          "pph21_ptkp",
          "overtime_premium",
          "thr_formula",
          "minimum_wage",
        ].map((kind, index) => ({
          id: `rate-${index}`,
          kind,
          effective_from: "2026-01-01",
          effective_to: null,
          // Production parity: demo seeding NEVER marks tables verified
          // and always carries entries the operator must verify.
          verified: false,
          verified_by: null,
          verified_at: null,
          source_note: "demo fixture — verify before production",
          entries: [
            {
              key: null,
              employee_share_bp: 0,
              employer_share_bp: 0,
              wage_cap: null,
              flat_amount: null,
              multiplier_bp: null,
              lower_bound: null,
              upper_bound: null,
              hours_per_month: null,
              note: "preview demo entry",
            },
          ],
        }));
      }
      return undefined as T;
    case "list_compensations":
      return mockCompensations.filter((item) => item.employee_id === args.employee_id) as T;
    case "compensation_for":
      return (mockCompensations
        .filter((item) => item.employee_id === args.employee_id && item.effective_from <= String(args.on))
        .sort((a, b) => (a.effective_from < b.effective_from ? 1 : -1))[0] ?? null) as T;
    case "set_compensation": {
      const input = args.input as {
        employee_id: string;
        effective_from: string;
        base_salary: number;
        fixed_allowances: number;
        variable_allowances: number;
      };
      const value: Compensation = {
        id: `comp-${mockCompensations.length + 1}`,
        employee_id: input.employee_id,
        effective_from: input.effective_from,
        base_salary: input.base_salary,
        fixed_allowances: input.fixed_allowances,
        variable_allowances: input.variable_allowances,
        currency: "IDR",
        created_at: now(),
        created_by: "mock-operator",
      };
      mockCompensations.push(value);
      return value as T;
    }
    case "compute_payroll_from_preview": {
      requireSession();
      const employee = state.employees[0];
      if (!employee) throw { code: "E_PAYROLL_EMPTY", message: "No employee with compensation" };
      const decisions = (args.decisions as {
        employee_id: string;
        deduct_missing_checkin_x2?: number;
        approved_overtime_minutes?: number;
      }[]) ?? [];
      const decision = decisions.find((item) => item.employee_id === employee.id);
      const deduct = decision?.deduct_missing_checkin_x2 ?? 0;
      const overtime = decision?.approved_overtime_minutes ?? 0;
      return mock<T>("compute_payroll", {
        kind: args.kind,
        period: args.period,
        inputs: [{
          employee_id: employee.id,
          employee_name: employee.full_name,
          base_salary: 10_000_000_00,
          fixed_allowances: 2_000_000_00,
          variable_allowances: 0,
          overtime_minutes: overtime,
          absence_days: Math.floor(deduct / 2),
          absence_half_days: deduct % 2,
          working_days: 20,
          bonus: 0,
          other_deductions: 0,
          loan_deduction: 0,
          service_months: 30,
          thr_absence_proration: false,
          severance_pay: 0,
          unused_leave_days_x2: 0,
          leave_payout_per_day: 0,
          note: null,
        }],
      });
    }
    case "export_payroll":
      requireSession();
      return 4096 as T;
    case "cancel_operation":
      return undefined as T;
    case "supersede_payroll": {
      requireSession();
      const run = state.payroll.find((item) => item.id === String(args.run_id));
      if (!run) throw { code: "E_NOT_FOUND", message: "Payroll run not found" };
      if (run.status === "superseded") throw { code: "E_ALREADY_SUPERSEDED", message: "this run has already been superseded" };
      run.status = "superseded";
      run.supersede_reason = String(args.reason ?? "");
      return run as T;
    }
    case "approve_payroll": {
      requireSession();
      const run = state.payroll.find((item) => item.id === String(args.run_id));
      if (!run) throw { code: "E_NOT_FOUND", message: "Payroll run not found" };
      run.status = "approved";
      run.approved_at = now();
      run.approved_by = "mock-operator";
      state.audit.push(makeAudit(state.audit.length, "payroll.approved", "payroll_run", run.period));
      return run as T;
    }
    case "payroll_run": {
      requireSession();
      const run = state.payroll.find((item) => item.id === String(args.run_id));
      if (!run) throw { code: "E_NOT_FOUND", message: "Payroll run not found" };
      return run as T;
    }
    case "reminders": {
      requireSession();
      const blessed: Reminder[] = [];
      for (const approval of state.approvals) {
        if (approval.status === "open" && approval.due_on && approval.due_on < new Date().toISOString().slice(0, 10)) {
          blessed.push({
            kind: "approval_overdue",
            title: `Overdue: ${approval.title}`,
            detail: approval.summary,
            code: "approval_overdue",
            params: { title: approval.title, summary: approval.summary, due_on: approval.due_on },
            due_on: approval.due_on,
            severity: "urgent",
            subject_type: "approval",
            subject_id: approval.id,
          });
        }
      }
      return blessed as T;
    }
    case "notifications":
      requireSession();
      return [] as T;
    case "mark_notification_read":
    case "dismiss_notification":
      requireSession();
      return true as T;
    case "leave_calendar": {
      requireSession();
      const year = Number(args.year);
      const month = Number(args.month);
      const days = Array.from(
        { length: new Date(Date.UTC(year, month, 0)).getUTCDate() },
        (_, index) => ({
          date: `${year}-${String(month).padStart(2, "0")}-${String(index + 1).padStart(2, "0")}`,
          working_day: new Date(Date.UTC(year, month - 1, index + 1)).getUTCDay() % 6 !== 0,
          holiday: null,
          approved: [],
          pending: [],
        }),
      );
      return { year, month, days, approved_requests: 0, pending_requests: 0, approved_days_x2: 0, pending_days_x2: 0 } as T;
    }
    case "loans":
      requireSession();
      return state.loans.filter(
        (loan) => !args.employee_id || loan.employee_id === String(args.employee_id),
      ) as T;
    case "annual_tax_reconciliation":
      requireSession();
      return { year: Number(args.year), lines: [], gross: 0, withheld: 0, tax_due: 0, over_withheld: 0 } as T;
    case "audit_anchor_status":
      requireSession();
      return {
        state: "ok",
        anchor_seq: state.audit.length,
        live_seq: state.audit.length,
        detail: "mock anchor",
        file: { state: "present", detail: "mock sidecar" },
        keychain: { state: "present", detail: "mock keychain" },
        repairable: false,
      } as T;
    case "inspect_audit_anchor":
    case "repair_audit_anchor":
    case "reanchor_audit_chain":
      requireSession();
      return {
        state: "ok",
        anchor_seq: state.audit.length,
        live_seq: state.audit.length,
        detail: "mock anchor repaired",
        file: { state: "present", detail: "mock sidecar" },
        keychain: { state: "present", detail: "mock keychain" },
        repairable: false,
      } as T;
    case "export_diagnostics":
      requireSession();
      return 0 as T;
    case "outbox_pending":
      requireSession();
      return state.messages.filter(
        (item) => item.status === "queued" && item.direction === "outbound",
      ) as T;
    case "audit_verify": {
      requireSession();
      return {
        entries: state.audit.length,
        head_hash: state.audit[state.audit.length - 1]?.entry_hash ?? null,
      } satisfies AuditVerification as T;
    }
    case "audit_recent_filtered": {
      requireSession();
      const filter = String(args.filter ?? "").toLowerCase();
      const limit = Math.min(200, Math.max(1, Number(args.limit ?? 50)));
      const offset = Math.max(0, Number(args.offset ?? 0));
      const newestFirst = [...state.audit].reverse();
      const matched = filter
        ? newestFirst.filter((entry) =>
            `${entry.action} ${entry.subject_type} ${entry.subject_id} ${entry.actor.display_name ?? entry.actor.actor_id}`
              .toLowerCase()
              .includes(filter),
          )
        : newestFirst;
      return {
        entries: matched.slice(offset, offset + limit),
        total: matched.length,
        limit,
        offset,
      } as T;
    }
    case "search": {
      requireSession();
      const query = String(args.query ?? "").toLowerCase();
      if (!query) return { hits: [], truncated: false } as T;
      const hits: SearchHit[] = [
        ...state.employees
          .filter((employee) => employee.full_name.toLowerCase().includes(query) || employee.job_title.toLowerCase().includes(query))
          .map((employee) => ({
            kind: "employee",
            id: employee.id,
            title: employee.full_name,
            subtitle: `${employee.job_title} · ${employee.org_unit}`,
          })),
        ...state.candidates
          .filter((candidate) => candidate.full_name.toLowerCase().includes(query))
          .map((candidate) => ({
            kind: "candidate",
            id: candidate.id,
            title: candidate.full_name,
            subtitle: candidate.headline ?? candidate.source,
          })),
        ...state.jobs
          .filter((job) => job.title.toLowerCase().includes(query) || job.org_unit.toLowerCase().includes(query))
          .map((job) => ({ kind: "job", id: job.id, title: job.title, subtitle: `${job.org_unit} · ${job.status}` })),
        ...state.policyDocs
          .filter((doc) => `${doc.title} ${doc.body}`.toLowerCase().includes(query))
          .map((doc) => ({ kind: "policy", id: doc.slug, title: doc.title, subtitle: doc.body.slice(0, 80) })),
      ];
      return { hits, truncated: hits.length >= 30 } as T;
    }
    case "export_payslips_html":
      requireSession();
      return 4096 as T;
    case "payslip":
    case "payslips_bulk": {
      requireSession();
      const run = state.payroll.find((item) => item.id === String(args.run_id));
      if (!run) {
        throw { code: "E_PAYSLIP_NOT_FOUND", message: "Payslip line not found" };
      }
      const items = (entries: [string, number][]) =>
        entries
          .filter(([, amount]) => amount !== 0)
          .map(([label, amount]) => ({ label, amount }));
      const buildView = (line: PayrollRun["lines"][number]) => {
        const employee = state.employees.find((item) => item.id === line.employee_id);
        return {
        run_id: run.id,
        kind: run.kind,
        period: run.period,
        status: run.status,
        company: state.company,
        employee_name: line.employee_name,
        employee_no: employee?.employee_no ?? null,
        job_title: employee?.job_title ?? null,
        earnings: items([
          ["Base salary", line.base_salary],
          ["Allowances", line.allowances],
          ["Overtime", line.overtime_pay],
          ["Bonus", line.bonus],
          ["Severance", line.severance_pay],
          ["Leave payout", line.leave_payout],
        ]),
        deductions: items([
          ["BPJS Kesehatan", line.bpjs_kesehatan_employee],
          ["BPJS JHT", line.bpjs_jht_employee],
          ["BPJS JP", line.bpjs_jp_employee],
          ["PPh 21", line.pph21],
          ["Other deductions", line.other_deductions],
        ]),
        employer_contributions: items([
          ["BPJS Kesehatan", line.bpjs_kesehatan_employer],
          ["BPJS JHT", line.bpjs_jht_employer],
          ["BPJS JP", line.bpjs_jp_employer],
          ["BPJS JKK", line.bpjs_jkk_employer],
          ["BPJS JKM", line.bpjs_jkm_employer],
        ]),
        gross: line.gross,
        total_deductions: line.total_deductions,
        net: line.net,
        employer_cost: line.employer_cost,
        notes: line.notes,
      };
      };
      if ("employee_id" in args && args.employee_id != null) {
        const line = run.lines.find((item) => item.employee_id === String(args.employee_id));
        if (!line) {
          throw { code: "E_PAYSLIP_NOT_FOUND", message: "Payslip line not found" };
        }
        return buildView(line) as T;
      }
      return run.lines.map((line) => buildView(line)) as T;
    }
    case "backup_set":
      requireSession();
      return 688128 as T;
    case "recovery_key":
      requireSession();
      return "0123456789abcdef".repeat(4) as T;
    case "change_password":
      requireSession();
      if (String(args.current_password ?? "").length < 1) {
        throw { code: "E_REAUTH_REQUIRED", message: "Current password required" };
      }
      if (String(args.new_password ?? "").length < 12) {
        throw { code: "E_PASSWORD", message: "Password must be at least 12 characters" };
      }
      return undefined as T;
    case "rotate_database_key":
      requireSession();
      return "fedcba9876543210".repeat(4) as T;
    case "list_shifts":
      requireSession();
      return state.shifts as T;
    case "search_employees": {
      requireSession();
      const needle = String(args.query ?? "").trim().toLowerCase();
      const limit = Number(args.limit ?? 10);
      return state.employees
        .filter((employee) => !needle || `${employee.full_name} ${employee.employee_no}`.toLowerCase().includes(needle))
        .slice(0, limit) as T;
    }
    case "import_attendance_csv":
    case "import_attendance_file":
      requireSession();
      return { imported: 0, skipped: 0, errors: ["Browser preview does not import CSV files"] } as T;
    case "record_checkin": {
      requireSession();
      const checkin: Checkin = {
        id: uuid(),
        employee_id: String(args.employee_id),
        date: String(args.date),
        in_minute: Number(args.in_minute),
        out_minute: Number(args.out_minute),
        source: "manual",
        note: (args.note as string | null) ?? null,
        created_at: now(),
      };
      const existing = state.checkins.findIndex(
        (item) => item.employee_id === checkin.employee_id && item.date === checkin.date,
      );
      if (existing >= 0) state.checkins[existing] = { ...checkin, id: state.checkins[existing].id };
      else state.checkins.push(checkin);
      return checkin as T;
    }
    case "list_checkins": {
      requireSession();
      const year = Number(args.year);
      const month = String(Number(args.month)).padStart(2, "0");
      const prefix = `${year}-${month}`;
      return state.checkins
        .filter((item) => item.employee_id === String(args.employee_id) && item.date.startsWith(prefix))
        .sort((a, b) => a.date.localeCompare(b.date)) as T;
    }
    case "update_checkin": {
      requireSession();
      const checkin = state.checkins.find((item) => item.id === String(args.checkin_id));
      if (!checkin) throw { code: "E_NOT_FOUND", message: "Check-in not found" };
      checkin.in_minute = Number(args.in_minute);
      checkin.out_minute = Number(args.out_minute);
      checkin.note = (args.note as string | null) ?? null;
      return checkin as T;
    }
    case "delete_checkin": {
      requireSession();
      state.checkins = state.checkins.filter((item) => item.id !== String(args.checkin_id));
      return undefined as T;
    }
    case "attendance_summary":
      requireSession();
      return { employee_id: String(args.employee_id), year: Number(args.year), month: Number(args.month), workdays: 22, present_days: 20, absent_days: 2, late_minutes: 15, overtime_minutes: 60, worked_minutes: 9600 } as T;
    case "company_report":
      requireSession();
      return { headcount: [{ org_unit: "Product", active: 1 }, { org_unit: "Design", active: 1 }], total_active: 2, payroll_cost: [], payroll_cost_truncated: false, leave_recap: [], hiring_funnel: state.jobs.map((job) => ({ job_id: job.id, title: job.title, applied: 1, interviewed: 0, offered: 0, hired: 0 })) } as T;
    case "org_tree":
      requireSession();
      return state.employees.map((e) => [e.employee_no, e.full_name, e.org_unit]) as T;
    case "set_job_status": {
      requireSession();
      const job = state.jobs.find((item) => item.id === String(args.job_id));
      if (!job) throw { code: "E_NOT_FOUND", message: "Job not found" };
      job.status = String(args.status) as Job["status"];
      return job as T;
    }
    case "advance_application": {
      requireSession();
      const application = state.applications.find((item) => item.id === String(args.application_id));
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      application.stage = String(args.stage) as Application["stage"];
      return application as T;
    }
    case "message_mailto":
      requireSession();
      return "mailto:candidate@example.com?subject=Interview" as T;
    case "interview_ics":
      requireSession();
      return "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n" as T;
    case "employee_file": {
      requireSession();
      const employee = findEmployee(String(args.employee_id));
      return { employee, contracts: [] } as T;
    }
    case "rank_applications":
      requireSession();
      return state.applications
        .filter((item) => item.job_id === String(args.job_id))
        .map((item) => {
          const evaluation = state.evaluations.find((e) => e.application_id === item.id);
          const candidate = state.candidates.find((c) => c.id === item.candidate_id);
          return {
            application_id: item.id,
            candidate_name: candidate?.full_name ?? "Candidate",
            stage: item.stage,
            overall_bp: evaluation?.overall_bp ?? null,
            sigma_bp: evaluation?.sigma_bp ?? null,
            flags: evaluation?.flags ?? [],
            has_evaluation: Boolean(evaluation),
          };
        })
        .sort((a, b) => (b.overall_bp ?? -1) - (a.overall_bp ?? -1)) as T;
    case "payroll_readiness":
      requireSession();
      return {
        run_id: String(args.run_id),
        blocking: 0,
        warnings: 0,
        lines: 1,
        ready: true,
        sentences: ["1 person, preview data."],
        reviews: [],
      } as T;
    case "attendance_findings":
      requireSession();
      return [{ kind: "clean", date: null, detail: "Preview data: full attendance." }] as T;
    case "document_health":
      requireSession();
      return { expiring: [], overdue_requests: [] } as T;
    case "daily_briefing":
      requireSession();
      return {
        sentences: [
          `${state.approvals.filter((a) => a.status === "open").length} open approvals.`,
          "Nothing else needs attention.",
        ],
        items: [
          {
            code: "approvals_open",
            params: { count: String(state.approvals.filter((a) => a.status === "open").length), urgent: "0" },
            text: `${state.approvals.filter((a) => a.status === "open").length} open approvals.`,
          },
          { code: "nothing_else", params: {}, text: "Nothing else needs attention." },
        ],
      } as T;
    case "agent_act": {
      requireSession();
      if (!state.provider) {
        throw { code: "E_PROVIDER_NOT_CONFIGURED", message: "set up Settings → Provider first, then ask" };
      }
      const q = String(args.question ?? "").toLowerCase();
      const has = (...words: string[]) => words.some((w) => q.includes(w));
      const ayu = state.employees[0];
      type MockProposal = {
        kind: string;
        title: string;
        summary: string;
        payload: Record<string, unknown>;
        missing: string[];
        requires_reauth?: boolean;
        proposal_id?: string | null;
      };
      const finish = (result: { type: "proposal"; proposal: MockProposal } | { type: "reply"; body: string; citations: unknown[] }): T => {
        if (result.type === "proposal") {
          const record: PersistedAskProposal = {
            id: `AP-mock-${state.askProposals.length + 1}`,
            status: "pending",
            resolution: null,
            kind: result.proposal.kind,
            title: result.proposal.title,
            summary: result.proposal.summary,
            payload: result.proposal.payload,
            missing: result.proposal.missing,
            requires_reauth: Boolean(result.proposal.requires_reauth),
          };
          state.askProposals.push(record);
          result.proposal.proposal_id = record.id;
          state.askTurns.push({
            question: String(args.question ?? ""),
            answer: `${record.title} — ${record.summary}`,
            citations: [],
            asked_at: now(),
            answered_at: now(),
            proposal: record,
          });
        } else {
          state.askTurns.push({
            question: String(args.question ?? ""),
            answer: result.body,
            citations: [],
            asked_at: now(),
            answered_at: now(),
            proposal: null,
          });
        }
        return result as T;
      };
      if (has("leave", "cuti") && has("record", "catat", "request", "minta", "apply", "ajuan", "days", "hari")) {
        return finish({
          type: "proposal",
          proposal: {
            kind: "record_leave",
            title: "Record leave",
            summary: `Annual leave for ${ayu.full_name}, Dec 7–9.`,
            payload: {
              employee_id: ayu.id,
              employee_name: ayu.full_name,
              leave_type_id: leaveTypeId,
              leave_type_name: "Annual leave",
              start_date: "2026-12-07",
              end_date: "2026-12-09",
              days_x2: 6,
              reason: "Family matter",
              half_day_start: false,
              half_day_end: false,
            },
            missing: [],
          },
        });
      }
      if (has("check", "hadir", "masuk", "checkin", "check-in")) {
        return finish({
          type: "proposal",
          proposal: {
            kind: "record_checkin",
            title: "Record check-in",
            summary: `Manual check-in for ${ayu.full_name}.`,
            payload: {
              employee_id: ayu.id,
              employee_name: ayu.full_name,
              date: "2026-12-01",
              in_minute: 480,
              out_minute: 1020,
              note: "",
            },
            missing: [],
          },
        });
      }
      if (has("job", "loker", "role", "lowongan", "position", "open")) {
        return finish({
          type: "proposal",
          proposal: {
            kind: "create_job",
            title: "Create job",
            summary: "Open a new Backend Engineer role in Product.",
            payload: { title: "Backend Engineer", org_unit: "Product" },
            missing: [],
          },
        });
      }
      if (has("advance", "move", "stage", "tahap", "interview")) {
        const app = state.applications[0];
        const candidate = state.candidates.find((c) => c.id === app.candidate_id);
        return finish({
          type: "proposal",
          proposal: {
            kind: "advance_application",
            title: "Move application",
            summary: `Move ${candidate?.full_name ?? "candidate"} to interview.`,
            payload: {
              application_id: app.id,
              candidate_name: candidate?.full_name ?? "",
              from_stage: app.stage,
              to_stage: "interview",
            },
            missing: [],
          },
        });
      }
      return finish({
        type: "reply",
        body: `Preview agent reply: ${String(args.question ?? "").slice(0, 140)}`,
        citations: [],
      });
    }
    case "agent_execute_proposal": {
      requireSession();
      // Claim-bound mirror: when a proposal_id is supplied it must name a
      // pending record, which then executes exactly once from its stored
      // kind/payload (mirrors the shell's by-id execution).
      const str = (v: unknown) => (v === null || v === undefined ? "" : String(v));
      const doneLine = (kind: string, payload: Record<string, unknown>) => {
        if (kind === "record_leave") {
          return `Leave recorded: ${str(payload.employee_name)} · ${str(payload.start_date)} → ${str(payload.end_date)}.`;
        }
        if (kind === "record_checkin") {
          return `Check-in recorded: ${str(payload.employee_name)} · ${str(payload.date)}.`;
        }
        if (kind === "create_job") {
          return `Job created: ${str(payload.title)} · ${str(payload.org_unit)}.`;
        }
        if (kind === "advance_application") {
          return `Moved: ${str(payload.candidate_name)} → ${str(payload.to_stage)}.`;
        }
        return `Done: ${kind}`;
      };
      const claimedId = args.proposal_id ? String(args.proposal_id) : null;
      if (claimedId) {
        const record = state.askProposals.find((item) => item.id === claimedId);
        if (!record || record.status !== "pending") {
          throw { code: "E_AGENT_PROPOSAL", message: "this proposal is no longer pending; it was already executed or cancelled" };
        }
        record.status = "executed";
        record.resolution = doneLine(record.kind, record.payload);
        return record.resolution as T;
      }
      const kind = String(args.kind ?? "");
      const payload = (args.payload ?? {}) as Record<string, unknown>;
      const done = doneLine(kind, payload);
      const pending = state.askProposals.find(
        (record) =>
          record.status === "pending" &&
          record.kind === kind &&
          JSON.stringify(record.payload) === JSON.stringify(payload),
      );
      if (pending) {
        pending.status = "executed";
        pending.resolution = done;
      }
      return done as T;
    }
    case "effect_status":
      requireSession();
      return { pending: 0, dead: [] } as T;
    case "retry_dead_letter_effect":
      requireSession();
      return 0 as T;
    case "ask_proposal_cancel": {
      requireSession();
      const record = state.askProposals.find((item) => item.id === String(args.proposal_id));
      if (!record || record.status !== "pending") {
        throw { code: "E_ASK_PROPOSAL_STATE", message: "this proposal is no longer pending" };
      }
      record.status = "cancelled";
      return undefined as T;
    }
    case "ask_history":
      requireSession();
      return [...state.askTurns] as T;
    case "ask_clear": {
      requireSession();
      const removed = state.askTurns.length;
      state.askTurns = [];
      state.askProposals = [];
      return removed as T;
    }
    case "provider_config":
      requireSession();
      return state.provider as T;
    case "provider_last_check":
      requireSession();
      return state.providerCheck as T;
    case "test_provider_connection":
      requireSession();
      if (!state.provider) throw { code: "E_PROVIDER_NOT_CONFIGURED", message: "configure a provider first" };
      state.providerCheck = {
        ok: true,
        code: "OK",
        message: "OK",
        latency_ms: 12,
        checked_at: now(),
      };
      return state.providerCheck as T;
    case "provider_presets":
      requireSession();
      return [
        { id: "chatgpt", label: "ChatGPT (OpenAI)", description: "OpenAI API.", provider: "openai", base_url: null, default_model: "gpt-4o-mini", fallback_models: ["gpt-4o-mini", "gpt-4o"], key_hint: "sk-…" },
        { id: "claude", label: "Claude (Anthropic)", description: "Anthropic Messages API.", provider: "anthropic", base_url: null, default_model: "claude-haiku-4-5", fallback_models: ["claude-haiku-4-5", "claude-sonnet-4-6"], key_hint: "sk-ant-…" },
        { id: "gemini", label: "Gemini (Google)", description: "Google GenerateContent API.", provider: "gemini", base_url: null, default_model: "gemini-2.5-flash", fallback_models: ["gemini-2.5-flash", "gemini-2.5-pro"], key_hint: "AIza…" },
        { id: "opencode_go", label: "OpenCode Go", description: "Gateway with catalog routing.", provider: "opencode_go", base_url: null, default_model: "deepseek-v4.1-flash", fallback_models: ["deepseek-v4.1-flash", "glm-5.3"], key_hint: "OpenCode Go key" },
        { id: "custom", label: "Custom (OpenAI-compatible)", description: "Ollama, OpenRouter, or any /v1-compatible gateway.", provider: "openai_compatible", base_url: "https://api.example.com/v1", default_model: "custom-model", fallback_models: [], key_hint: "Key issued by your gateway" },
      ] as T;
    case "list_provider_models": {
      requireSession();
      const key = String(args.api_key ?? "");
      if (!key && !(state.provider && (state.provider as { has_key?: boolean }).has_key)) {
        throw { code: "E_PROVIDER_KEY", message: "paste an API key first" };
      }
      const provider = String(args.provider ?? "openai");
      const curated: Record<string, string[]> = {
        openai: ["gpt-4o-mini", "gpt-4o"],
        anthropic: ["claude-haiku-4-5", "claude-sonnet-4-6"],
        gemini: ["gemini-2.5-flash", "gemini-2.5-pro"],
        opencode_go: ["deepseek-v4.1-flash", "glm-5.3"],
        openai_compatible: [],
      };
      return (curated[provider] ?? []) as T;
    }
    case "set_provider_config": {
      requireSession();
      const request = args.request as {
        provider: string;
        base_url: string | null;
        model: string;
        api_key: string | null;
        consent: boolean;
      } | null;
      if (request === null) {
        state.provider = null;
        state.providerCheck = null;
        return null as T;
      }
      if (!request.consent) throw { code: "E_PROVIDER_CONSENT", message: "tick the consent box" };
      if (!["openai", "anthropic", "gemini", "openai_compatible", "opencode_go"].includes(String(request.provider))) {
        throw { code: "E_PROVIDER_CONFIG", message: "unknown provider" };
      }
      if (!request.model) throw { code: "E_PROVIDER_CONFIG", message: "pick a model" };
      const already = state.provider as { has_key?: boolean } | null;
      if (!request.api_key && !(already && already.has_key)) {
        throw { code: "E_PROVIDER_KEY", message: "paste an API key first" };
      }
      state.provider = {
        provider: request.provider,
        base_url: request.base_url ?? null,
        model: request.model,
        api_key_env: "HRAGENTS_PROVIDER_KEY",
        has_key: true,
        updated_at: now(),
        updated_by: "mock-operator",
      };
      state.providerCheck = null;
      return state.provider as T;
    }
    case "setting_get":
      if (args.key === "security.idle_lock_minutes") return 15 as T;
      if (args.key === "ask.retention_days") return 90 as T;
      if (args.key === "payroll.workweek_mask") return 31 as T;
      return null as T;
    case "setting_set":
      return undefined as T;
    case "set_idle_lock_minutes":
      return undefined as T;
    case "set_ask_retention_days":
      return undefined as T;
    case "begin_import_batch": {
      requireSession();
      const files = (args.files as { filename: string }[]) ?? [];
      const id = uuid();
      mockBatchFiles.set(id, files.map((file) => file.filename));
      return id as T;
    }
    case "stage_import_batch_chunk":
      requireSession();
      return {
        staged_bytes: Number(args.offset) + 1024,
        complete: Boolean(args.last),
      } as T;
    case "commit_import_batch": {
      requireSession();
      const batchId = String(args.batch_id);
      const files = mockBatchFiles.get(batchId) ?? [];
      mockBatchFiles.delete(batchId);
      return {
        batch_id: batchId,
        imported: files.length,
        duplicates: 0,
        failed: 0,
        items: files.map((filename) => ({
          filename,
          status: "imported",
          candidate_id: uuid(),
          application_id: uuid(),
          document_id: uuid(),
        })),
      } as T;
    }
    case "grant_batch_consent":
      requireSession();
      return 1 as T;
    case "score_import_batch":
      requireSession();
      return { scored: 1, skipped_no_consent: 0, failed: 0 } as T;
    case "list_import_batches":
      requireSession();
      return [] as T;
    case "cancel_import_batch":
      mockBatchFiles.delete(String(args.batch_id));
      return undefined as T;
    case "create_loan": {
      requireSession();
      const loan: EmployeeLoan = {
        id: uuid(),
        employee_id: String(args.employee_id),
        principal: Number(args.principal_sen),
        monthly_installment: Number(args.monthly_installment_sen),
        outstanding: Number(args.principal_sen),
        start_date: String(args.start_date),
        status: "active",
        note: args.note ? String(args.note) : null,
        created_at: now(),
        updated_at: now(),
      };
      state.loans.push(loan);
      state.audit.push(makeAudit(state.audit.length, "loan.created", "loan", loan.id));
      return loan as T;
    }
    case "close_loan": {
      requireSession();
      const loan = state.loans.find((item) => item.id === String(args.loan_id));
      if (!loan) throw { code: "E_NOT_FOUND", message: "Loan not found" };
      loan.status = "closed";
      loan.updated_at = now();
      state.audit.push(makeAudit(state.audit.length, "loan.closed", "loan", String(args.reason ?? "")));
      return loan as T;
    }
    case "create_shift": {
      requireSession();
      const shift: Shift = {
        id: uuid(),
        name: String(args.name),
        start_minute: Number(args.start_minute),
        end_minute: Number(args.end_minute),
        grace_minutes: Number(args.grace_minutes),
        workdays_mask: Number(args.workdays_mask),
      };
      state.shifts.push(shift);
      return shift as T;
    }
    case "decide_approval": {
      requireSession();
      const approval = state.approvals.find((item) => item.id === String(args.approval_id));
      if (!approval) throw { code: "E_NOT_FOUND", message: "Approval not found" };
      approval.status = args.approve ? "approved" : "rejected";
      approval.decided_by = "mock-operator";
      approval.decided_at = now();
      approval.decision_note = String(args.note ?? "");
      state.audit.push(makeAudit(state.audit.length, `approval.${approval.status}`, "approval", approval.title));
      return approval as T;
    }
    case "request_rejection_override": {
      requireSession();
      const application = state.applications.find((item) => item.id === String(args.application_id));
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      const evaluation = state.evaluations.find((item) => item.application_id === application.id);
      if (!evaluation || evaluation.overall_bp < 6000) return null as T;
      const existing = state.approvals.find(
        (item) => item.kind === "rejection_override" && item.subject_id === application.id && item.status === "open",
      );
      if (existing) return existing as T;
      const candidate = state.candidates.find((item) => item.id === application.candidate_id);
      const approval: ApprovalRequest = {
        id: `AP-${uuid().slice(0, 8)}`,
        kind: "rejection_override",
        title: `Reject ${candidate?.full_name ?? "candidate"} above the merit floor`,
        summary: String(args.reason ?? ""),
        subject_type: "application",
        subject_id: application.id,
        status: "open",
        priority: "high",
        due_on: null,
        requested_by: "mock-operator",
        created_at: now(),
        decided_by: null,
        decided_at: null,
        decision_note: null,
      };
      state.approvals.unshift(approval);
      return approval as T;
    }
    case "resolve_payroll_anomaly":
    case "resolve_payroll_anomaly_bulk": {
      requireSession();
      const run = state.payroll.find((item) => item.id === String(args.run_id));
      if (!run) throw { code: "E_NOT_FOUND", message: "Payroll run not found" };
      const bulk = args.employee_id == null;
      run.anomalies = run.anomalies.filter(
        (anomaly) =>
          !(
            anomaly.code === String(args.code ?? "") &&
            anomaly.severity === "error" &&
            (bulk || anomaly.employee_id === String(args.employee_id ?? ""))
          ),
      );
      state.audit.push(makeAudit(state.audit.length, "payroll.anomaly_resolved", "payroll_run", String(args.code ?? "")));
      return run as T;
    }
    case "generate_offer_letter": {
      requireSession();
      const offer = state.offers.find((item) => item.id === String(args.offer_id));
      if (!offer) throw { code: "E_NOT_FOUND", message: "Offer not found" };
      const application = state.applications.find((item) => item.id === offer.application_id);
      const document: Document = {
        id: uuid(),
        owner_type: "candidate",
        owner_id: application?.candidate_id ?? "",
        filename: `offer-${offer.id.slice(0, 8)}.pdf`,
        mime_type: "application/pdf",
        sha256: "e".repeat(64),
        size_bytes: 1024,
        status: "pending",
        expires_on: null,
        uploaded_at: now(),
        verified_at: null,
        verified_by: null,
        rejection_reason: null,
        tags: ["offer-letter"],
      };
      state.documents.unshift(document);
      offer.letter_document_id = document.id;
      return document as T;
    }
    case "sign_and_accept_offer": {
      requireSession();
      const offer = state.offers.find((item) => item.id === String(args.offer_id));
      if (!offer) throw { code: "E_NOT_FOUND", message: "Offer not found" };
      if (!args.consent) throw { code: "E_SIGNATURE_CONSENT", message: "The candidate must confirm acceptance" };
      const application = state.applications.find((item) => item.id === offer.application_id);
      const candidate = application ? state.candidates.find((item) => item.id === application.candidate_id) : undefined;
      const normalize = (value: string) => value.split(/\s+/).join(" ").trim().toLowerCase();
      if (!candidate || normalize(String(args.signer_name ?? "")) !== normalize(candidate.full_name)) {
        throw { code: "E_SIGNATURE_NAME", message: "The typed name must match the candidate's full name exactly" };
      }
      offer.status = "accepted";
      offer.signature_name = String(args.signer_name);
      offer.signature_hash = "e".repeat(64);
      offer.signed_at = now();
      offer.decided_at = now();
      if (application) application.stage = "hired";
      state.audit.push(makeAudit(state.audit.length, "offer.signed_accepted", "offer", offer.id));
      return offer as T;
    }
    case "update_employee": {
      requireSession();
      const employee = state.employees.find((item) => item.id === String(args.employee_id));
      if (!employee) throw { code: "E_NOT_FOUND", message: "Employee not found" };
      Object.assign(employee, (args.input ?? {}) as Partial<Employee>);
      employee.version = (employee.version ?? 1) + 1;
      employee.updated_at = now();
      return employee as T;
    }
    case "upsert_rate_table": {
      requireSession();
      const incoming = args.table as RateTable;
      const table: RateTable = { ...incoming, verified: false, verified_by: null, verified_at: null, source_note: null };
      const index = state.rateTables.findIndex((item) => item.id === table.id);
      if (index >= 0) state.rateTables[index] = table;
      else state.rateTables.push(table);
      return table as T;
    }
    case "verify_rate_table": {
      requireSession();
      const table = state.rateTables.find((item) => item.id === String(args.table_id));
      if (!table) throw { code: "E_NOT_FOUND", message: "Rate table not found" };
      table.verified = true;
      table.verified_by = "Rina";
      table.verified_at = now();
      table.source_note = String(args.source_note ?? "");
      return table as T;
    }
    case "skip_onboarding_step": {
      requireSession();
      const plan = state.onboarding[String(args.employee_id)];
      if (!plan) throw { code: "E_NOT_FOUND", message: "Onboarding plan not found" };
      const step = plan.steps.find((item) => item.key === String(args.step_key));
      if (!step) throw { code: "E_NOT_FOUND", message: "Step not found" };
      step.status = "skipped";
      step.notes = String(args.reason ?? "");
      if (plan.steps.every((item) => item.status === "done" || item.status === "skipped")) {
        plan.status = "completed";
        plan.completed_at = now();
      }
      state.audit.push(makeAudit(state.audit.length, "onboarding.step_skipped", "onboarding_plan", step.title));
      return plan as T;
    }
    case "skip_offboarding_step": {
      requireSession();
      const plan = state.offboarding[String(args.employee_id)];
      if (!plan) throw { code: "E_NOT_FOUND", message: "Offboarding plan not found" };
      const step = plan.steps.find((item) => item.key === String(args.step_key));
      if (!step) throw { code: "E_NOT_FOUND", message: "Step not found" };
      step.status = "skipped";
      step.notes = String(args.reason ?? "");
      state.audit.push(makeAudit(state.audit.length, "offboarding.step_skipped", "offboarding_plan", step.title));
      return plan as T;
    }
    case "workweek_mask":
      requireSession();
      return 31 as T;
    case "set_workweek_mask":
      requireSession();
      return undefined as T;
    case "legacy_import_pick":
      requireSession();
      return null as T;
    case "legacy_import_commit":
      requireSession();
      return { source_hash: "", committed: true, tables: [], skipped_tables: [], managers_linked: 0, managers_unresolved: 0, drafts_skipped: 0, non_final_skipped: 0, already_imported: false } as T;
    case "restart_app":
      return undefined as T;
    case "restore_backup_set":
      requireSession();
      return { snapshot_path: String(args.archive ?? "mock-backup"), audit_entries: state.audit.length, documents: state.documents.length } as T;
    case "attendance_portal_config":
      return { enabled: false, port: 17890, locations: [] } satisfies AttendancePortalConfig as T;
    case "save_attendance_portal_config":
      return args.config as T;
    case "portal_server_status":
      return { enabled: false, running: false, port: 17890, urls: [], error: null } satisfies PortalServerStatus as T;
    case "set_employee_portal_pin":
      return {
        employee_id: String(args.employee_id),
        employee_no: "E-1001",
        full_name: "Mock Employee",
        pin: String(args.pin ?? "123456"),
      } as T;
    case "revoke_employee_portal_credential":
      return undefined as T;
    case "employee_portal_status":
      return [] as T;
    case "list_portal_punches":
      return [] as T;
    case "approve_portal_punch":
    case "reject_portal_punch": {
      const rejected = name === "reject_portal_punch";
      const punch: PortalPunch = {
        id: String(args.punch_id),
        employee_id: uuid(),
        work_date: "2026-01-01",
        kind: "in",
        at: now(),
        minute: 480,
        latitude: 0,
        longitude: 0,
        accuracy_m: null,
        distance_m: 10,
        location_id: "loc-1",
        location_name: "Kantor Pusat",
        radius_m: 150,
        status: rejected ? "rejected" : "approved",
        review_note: rejected ? String(args.reason ?? "") : args.note == null ? null : String(args.note),
        reviewed_by: "mock-operator",
        reviewed_at: now(),
        created_at: now(),
      };
      return punch as T;
    }
    case "list_complaints":
      return [] as T;
    case "complaint_detail": {
      const complaint: ComplaintView = {
        id: String(args.complaint_id),
        anonymous: false,
        category: "attendance",
        title: "Mock complaint",
        body: "Mock body text",
        status: "open",
        created_at: now(),
        updated_at: now(),
        employee_name: "Mock Employee",
        employee_no: "E-1001",
        message_count: 0,
      };
      return { complaint, messages: [] } satisfies ComplaintDetailView as T;
    }
    case "reply_complaint": {
      const input = (args.input ?? {}) as ComplaintReplyInput;
      const complaintId = String(input.complaint_id ?? "");
      const status: ComplaintView["status"] =
        input.status === "open" ||
        input.status === "in_review" ||
        input.status === "resolved" ||
        input.status === "rejected"
          ? input.status
          : "in_review";
      return {
        complaint: {
          id: complaintId,
          anonymous: false,
          category: "attendance",
          title: "Mock complaint",
          body: "Mock body text",
          status,
          created_at: now(),
          updated_at: now(),
          employee_name: "Mock Employee",
          employee_no: "E-1001",
          message_count: 1,
        },
        messages: [
          {
            id: uuid(),
            complaint_id: complaintId,
            author: "hr",
            operator_id: "mock-operator",
            body: input.body ?? "",
            created_at: now(),
          },
        ],
      } satisfies ComplaintDetailView as T;
    }
    case "email_config":
      return {
        config: {
          from_name: "",
          from_email: "",
          reply_to: null,
          enabled: false,
          automation_enabled: false,
        },
        configured: false,
      } satisfies EmailConfigView as T;
    case "save_email_config": {
      const input = (args.input ?? {}) as EmailConfigInput;
      return {
        config: {
          from_name: input.from_name,
          from_email: input.from_email,
          reply_to: input.reply_to ?? null,
          enabled: !!input.enabled,
          automation_enabled: !!input.automation_enabled,
        },
        configured: !input.clear_key && (!!input.api_key || false),
      } satisfies EmailConfigView as T;
    }
    case "send_test_email":
    case "send_candidate_message_email": {
      const entry: EmailOutboxEntry = {
        id: uuid(),
        event: "test",
        to_address: "test@example.com",
        subject: "Test",
        body: "Test",
        status: "sent",
        provider: "resend",
        provider_id: "mock",
        error: null,
        attempts: 1,
        created_at: now(),
        sent_at: now(),
      };
      state.emailOutbox.unshift(entry);
      return entry as T;
    }
    case "retry_email_outbox": {
      const existing = state.emailOutbox.find((item) => item.id === String(args.id));
      if (existing) {
        existing.status = "sent";
        existing.provider_id = existing.provider_id ?? "mock";
        existing.error = null;
        existing.attempts += 1;
        existing.sent_at = now();
        return { ...existing } as T;
      }
      return {
        id: uuid(),
        event: "test",
        to_address: "test@example.com",
        subject: "Test",
        body: "Test",
        status: "sent",
        provider: "resend",
        provider_id: "mock",
        error: null,
        attempts: 1,
        created_at: now(),
        sent_at: now(),
      } satisfies EmailOutboxEntry as T;
    }
    case "dispatch_email_outbox": {
      requireSession();
      let delivered = 0;
      for (const entry of state.emailOutbox) {
        if (delivered >= 20) break;
        if (entry.status !== "queued") continue;
        entry.status = "sent";
        entry.provider_id = entry.provider_id ?? "mock";
        entry.error = null;
        entry.attempts += 1;
        entry.sent_at = now();
        delivered += 1;
      }
      return delivered as T;
    }
    case "list_email_outbox":
      return state.emailOutbox.slice(0, Number(args.limit ?? 25)) as T;
    case "messaging_config": {
      requireSession();
      return {
        config: { ...state.messagingConfig.config },
        twilio_configured: state.messagingConfig.twilio_configured,
        meta_configured: state.messagingConfig.meta_configured,
      } satisfies MessagingConfigView as T;
    }
    case "save_messaging_config": {
      requireSession();
      const input = (args.input ?? {}) as Record<string, unknown>;
      const provider = String(input.provider ?? state.messagingConfig.config.provider);
      if (provider !== "twilio" && provider !== "meta") {
        throw { code: "E_MESSAGING_CONFIG", message: "provider must be twilio or meta" };
      }
      const clearTwilio = Boolean(input.clear_twilio_token);
      const clearMeta = Boolean(input.clear_meta_token);
      const twilioToken =
        typeof input.twilio_auth_token === "string" ? input.twilio_auth_token.trim() : "";
      const metaToken =
        typeof input.meta_access_token === "string" ? input.meta_access_token.trim() : "";
      const twilioConfigured = clearTwilio
        ? false
        : twilioToken !== "" || state.messagingConfig.twilio_configured;
      const metaConfigured = clearMeta
        ? false
        : metaToken !== "" || state.messagingConfig.meta_configured;
      const callback =
        typeof input.twilio_status_callback_url === "string"
          ? input.twilio_status_callback_url.trim()
          : "";
      state.messagingConfig = {
        config: {
          provider,
          enabled: Boolean(input.enabled),
          twilio_account_sid: String(input.twilio_account_sid ?? "").trim(),
          twilio_sms_from: String(input.twilio_sms_from ?? "").trim(),
          twilio_whatsapp_from: String(input.twilio_whatsapp_from ?? "").trim(),
          twilio_status_callback_url: callback || null,
          meta_phone_number_id: String(input.meta_phone_number_id ?? "").trim(),
        },
        twilio_configured: twilioConfigured,
        meta_configured: metaConfigured,
      };
      return {
        config: { ...state.messagingConfig.config },
        twilio_configured: state.messagingConfig.twilio_configured,
        meta_configured: state.messagingConfig.meta_configured,
      } satisfies MessagingConfigView as T;
    }
    case "list_messaging_outbox": {
      requireSession();
      return state.messagingOutbox.slice(0, Number(args.limit ?? 20)) as T;
    }
    case "retry_messaging_outbox": {
      requireSession();
      const existing = state.messagingOutbox.find((item) => item.id === String(args.id));
      if (!existing) throw { code: "E_NOT_FOUND", message: "Messaging outbox entry not found" };
      if (existing.status === "sent" || existing.status === "delivered") {
        throw { code: "E_MESSAGING_SENT", message: "This message was already sent." };
      }
      if (!state.messagingConfig.config.enabled) {
        throw { code: "E_MESSAGING_DISABLED", message: "Messaging is not enabled." };
      }
      existing.status = "sent";
      existing.provider_message_id = existing.provider_message_id ?? "mock-provider-id";
      existing.error = null;
      existing.error_code = null;
      existing.attempts += 1;
      existing.sent_at = now();
      existing.updated_at = now();
      return { ...existing } as T;
    }
    case "dispatch_messaging_outbox": {
      requireSession();
      if (!state.messagingConfig.config.enabled) {
        throw { code: "E_MESSAGING_DISABLED", message: "Messaging is not enabled." };
      }
      let delivered = 0;
      for (const entry of state.messagingOutbox) {
        if (delivered >= 20) break;
        if (entry.status !== "queued") continue;
        entry.status = "sent";
        entry.provider_message_id = entry.provider_message_id ?? "mock-provider-id";
        entry.error = null;
        entry.error_code = null;
        entry.attempts += 1;
        entry.sent_at = now();
        entry.updated_at = now();
        delivered += 1;
      }
      return delivered as T;
    }
    case "send_candidate_message_messaging": {
      const session = requireSession();
      const channel = String(args.channel ?? "");
      if (channel !== "sms" && channel !== "whatsapp") {
        throw { code: "E_MESSAGING_CHANNEL", message: "channel must be sms or whatsapp" };
      }
      const message = state.messages.find((item) => item.id === String(args.message_id));
      if (!message) throw { code: "E_NOT_FOUND", message: "Message not found" };
      if (message.direction !== "outbound") {
        throw { code: "E_MESSAGE_CHANNEL", message: "Only outbound messages can be sent" };
      }
      if (channel === "whatsapp" && message.channel !== "whatsapp") {
        throw { code: "E_MESSAGE_CHANNEL", message: "Only WhatsApp-channel messages can use the WhatsApp gateway" };
      }
      if (channel === "sms" && message.channel === "email") {
        throw { code: "E_MESSAGE_CHANNEL", message: "Email-channel messages cannot use the SMS gateway" };
      }
      if (message.status === "sent") {
        throw { code: "E_MESSAGE_SENT", message: "This message is already marked sent." };
      }
      if (message.status === "cancelled") {
        throw { code: "E_MESSAGE_CANCELLED", message: "This message was cancelled." };
      }
      const candidate = state.candidates.find((item) => item.id === message.candidate_id);
      if (!candidate) throw { code: "E_NOT_FOUND", message: "Candidate not found" };
      if (candidate.consent !== "granted") {
        throw { code: "E_CONSENT_REQUIRED", message: "Candidate consent is not granted." };
      }
      const phone = (candidate.phone ?? "").trim();
      if (!phone) throw { code: "E_CANDIDATE_PHONE", message: "Candidate has no phone number." };
      if (!state.messagingConfig.config.enabled) {
        throw { code: "E_MESSAGING_DISABLED", message: "Messaging is not enabled." };
      }
      const tokenConfigured =
        state.messagingConfig.config.provider === "meta"
          ? state.messagingConfig.meta_configured
          : state.messagingConfig.twilio_configured;
      if (!tokenConfigured) {
        throw { code: "E_MESSAGING_KEY", message: "Provider token is not configured." };
      }
      if (channel === "sms" && state.messagingConfig.config.provider === "meta") {
        throw { code: "E_PROVIDER_UNSUPPORTED", message: "Meta WhatsApp Cloud cannot send SMS." };
      }
      const entry: MessagingOutboxEntry = {
        id: uuid(),
        provider: state.messagingConfig.config.provider,
        channel,
        recipient_msisdn: phone.replace(/[^+\d]/g, ""),
        sender_msisdn: null,
        purpose: "recruitment",
        template_id: null,
        body: message.body,
        status: "sent",
        provider_message_id: "mock-provider-id",
        error: null,
        error_code: null,
        attempts: 1,
        candidate_id: candidate.id,
        application_id: message.application_id,
        employee_id: null,
        complaint_id: null,
        message_id: message.id,
        created_by: session.operator_id,
        created_at: now(),
        sent_at: now(),
        updated_at: now(),
      };
      state.messagingOutbox.unshift(entry);
      return entry as T;
    }
    case "psych_provider_config": {
      requireSession();
      return {
        config: {
          ...state.psychConfig.config,
          required_scale_minimums: { ...state.psychConfig.config.required_scale_minimums },
        },
        secret_configured: state.psychConfig.secret_configured,
      } satisfies PsychProviderConfigView as T;
    }
    case "save_psych_provider_config": {
      requireSession();
      const input = (args.input ?? {}) as Record<string, unknown>;
      const minimums: Record<string, number> = {};
      const raw = input.required_scale_minimums;
      if (raw && typeof raw === "object") {
        for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
          minimums[key] = Number(value);
        }
      }
      const clearSecret = Boolean(input.clear_secret);
      const secret =
        typeof input.provider_secret === "string" ? input.provider_secret.trim() : "";
      state.psychConfig = {
        config: {
          provider_id: String(input.provider_id ?? "").trim(),
          min_aptitude_bp:
            input.min_aptitude_bp == null ? null : Math.round(Number(input.min_aptitude_bp)),
          required_scale_minimums: minimums,
        },
        secret_configured: clearSecret
          ? false
          : secret !== "" || state.psychConfig.secret_configured,
      };
      return {
        config: {
          ...state.psychConfig.config,
          required_scale_minimums: { ...state.psychConfig.config.required_scale_minimums },
        },
        secret_configured: state.psychConfig.secret_configured,
      } satisfies PsychProviderConfigView as T;
    }
    case "create_candidate_interview": {
      requireSession();
      const input = (args.input ?? {}) as {
        application_id?: string;
        questions?: { id?: string; text?: string; rubric_hint?: string }[];
        valid_for_hours?: number;
      };
      const application = state.applications.find(
        (item) => item.id === String(input.application_id ?? ""),
      );
      if (!application) throw { code: "E_NOT_FOUND", message: "Application not found" };
      if (["hired", "rejected", "withdrawn"].includes(application.stage)) {
        throw { code: "E_APPLICATION_CLOSED", message: "This application is already closed." };
      }
      const candidate = state.candidates.find((item) => item.id === application.candidate_id);
      if (!candidate || candidate.consent !== "granted") {
        throw { code: "E_CONSENT_REQUIRED", message: "Consent is not granted." };
      }
      const questions = (input.questions ?? []).map((item) => ({
        id: String(item.id ?? "").trim(),
        text: String(item.text ?? "").trim(),
        rubric_hint: String(item.rubric_hint ?? "").trim(),
      }));
      if (questions.length === 0 || questions.some((item) => !item.id || !item.text)) {
        throw {
          code: "E_CANDIDATE_INTERVIEW",
          message: "An interview needs questions with ids and text.",
        };
      }
      const hours = input.valid_for_hours ?? 168;
      if (!Number.isInteger(hours) || hours < 1 || hours > 336) {
        throw {
          code: "E_CANDIDATE_INTERVIEW",
          message: "valid_for_hours must be within 1..=336",
        };
      }
      const nowSecs = Math.floor(Date.now() / 1000);
      const view: CandidateInterviewView = {
        id: uuid(),
        application_id: application.id,
        state: "draft",
        questions,
        consent_notice_version: "ai-evidence-v1",
        approved_by: "",
        reviewed_by: "",
        sent_at: null,
        opened_at: null,
        expires_at: nowSecs + hours * 3600,
        submitted_at: null,
        reviewed_at: null,
        answers: [],
        expired: false,
      };
      state.candidateInterviews.push(view);
      return { ...view, questions: [...view.questions], answers: [] } as T;
    }
    case "approve_candidate_interview": {
      const session = requireSession();
      const interview = state.candidateInterviews.find(
        (item) => item.id === String(args.session_id),
      );
      if (!interview) throw { code: "E_NOT_FOUND", message: "Interview not found" };
      if (interview.state !== "draft" || interview.approved_by) {
        throw {
          code: "E_CANDIDATE_INTERVIEW",
          message: "Only an unapproved draft interview can be approved.",
        };
      }
      interview.approved_by = session.operator_id;
      return { ...interview, questions: [...interview.questions], answers: [...interview.answers] } as T;
    }
    case "send_candidate_interview": {
      requireSession();
      const interview = state.candidateInterviews.find(
        (item) => item.id === String(args.session_id),
      );
      if (!interview) throw { code: "E_NOT_FOUND", message: "Interview not found" };
      if (interview.state !== "draft" || !interview.approved_by) {
        throw {
          code: "E_CANDIDATE_INTERVIEW",
          message: "Only an approved draft interview can be sent.",
        };
      }
      const nowSecs = Math.floor(Date.now() / 1000);
      interview.state = "sent";
      interview.sent_at = nowSecs;
      interview.expired = false;
      const inviteToken = "0123456789abcdef".repeat(4);
      return {
        session: {
          ...interview,
          questions: [...interview.questions],
          answers: [...interview.answers],
        },
        invite_token: inviteToken,
        invite_path: `/candidate-interview?token=${inviteToken}`,
      } satisfies CandidateInterviewInviteView as T;
    }
    case "list_candidate_interviews": {
      requireSession();
      const applicationId = args.application_id ? String(args.application_id) : null;
      return state.candidateInterviews
        .filter((item) => !applicationId || item.application_id === applicationId)
        .map((item) => ({
          ...item,
          questions: [...item.questions],
          answers: [...item.answers],
        })) as T;
    }
    case "mark_candidate_interview_reviewed": {
      requireSession();
      const interview = state.candidateInterviews.find(
        (item) => item.id === String(args.session_id),
      );
      if (!interview) throw { code: "E_NOT_FOUND", message: "Interview not found" };
      if (interview.state !== "submitted") {
        throw {
          code: "E_CANDIDATE_INTERVIEW",
          message: "Only a submitted interview can be marked reviewed.",
        };
      }
      interview.state = "reviewed";
      interview.reviewed_by = state.session?.operator_id ?? "mock-operator";
      interview.reviewed_at = Math.floor(Date.now() / 1000);
      return { ...interview, questions: [...interview.questions], answers: [...interview.answers] } as T;
    }
    case "export_job_board_feed": {
      requireSession();
      const boardKind = String(args.board_kind ?? "").trim();
      if (!["indeed_xml", "generic_json", "rss", "json_ld"].includes(boardKind)) {
        throw {
          code: "E_BOARD_KIND",
          message: "board kind must be indeed_xml, generic_json, rss, or json_ld",
        };
      }
      const companyName = String(args.company_name ?? "").trim();
      if (!companyName) {
        throw { code: "E_BOARD_COMPANY", message: "Company name is required." };
      }
      const applyBaseUrl = String(args.apply_base_url ?? "").trim();
      if (!/^https?:\/\/\S+$/i.test(applyBaseUrl)) {
        throw { code: "E_BOARD_BASE_URL", message: "Apply base URL must be an absolute http(s) URL." };
      }
      const sourceTag = String(args.source_tag ?? "").trim();
      if (!/^[A-Za-z0-9_-]{1,32}$/.test(sourceTag)) {
        throw {
          code: "E_BOARD_SOURCE_TAG",
          message: "Source tag must be 1-32 letters, digits, dashes, or underscores.",
        };
      }
      const jobs = state.jobs.filter((job) => job.status === "open");
      const base = applyBaseUrl.replace(/\/+$/, "");
      const payload =
        boardKind === "indeed_xml"
          ? `<source><publisher>${companyName}</publisher>${jobs
              .map(
                (job) =>
                  `<job><title>${job.title}</title><jobkey>${job.id}</jobkey><url>${base}/${job.id}</url></job>`,
              )
              .join("")}</source>`
          : JSON.stringify(
              {
                company: companyName,
                apply_base_url: base,
                source_tag: sourceTag,
                jobs: jobs.map((job) => ({
                  id: job.id,
                  title: job.title,
                  location: job.location,
                  url: `${base}/${job.id}`,
                })),
              },
              null,
              2,
            );
      return {
        payload,
        format: boardKind,
        source_tag: sourceTag,
        count: jobs.length,
        generated_at: now(),
      } satisfies JobBoardExportView as T;
    }
    case "replace_document": {
      requireSession();
      const reason = String(args.reason ?? "").trim();
      if (reason.length < 5) {
        throw {
          code: "E_DOCUMENT_REPLACE_REASON",
          message: "replacing a document needs a reason of at least 5 characters",
        };
      }
      const docIndex = state.documents.findIndex(
        (item) => item.id === String(args.document_id ?? ""),
      );
      if (docIndex < 0) throw { code: "E_NOT_FOUND", message: "Document not found" };
      const old = state.documents[docIndex];
      if (mockReplacedDocumentIds.has(old.id)) {
        throw {
          code: "E_DOCUMENT_ALREADY_REPLACED",
          message: "this document has already been replaced",
        };
      }
      const base64 = String(args.base64 ?? "");
      if (!base64) throw { code: "E_DOCUMENT_EMPTY", message: "The replacement file is empty." };
      if (mockDocumentBase64.get(old.id) === base64) {
        throw {
          code: "E_DOCUMENT_REPLACE_IDENTICAL",
          message: "the replacement bytes are identical to the current document",
        };
      }
      const tags = Array.isArray(args.tags) ? args.tags.map((tag) => String(tag)) : [];
      const replacement: Document = {
        id: uuid(),
        owner_type: old.owner_type,
        owner_id: old.owner_id,
        filename: String(args.filename ?? old.filename),
        mime_type: String(args.mime_type ?? old.mime_type),
        sha256: "f".repeat(64),
        size_bytes: Math.max(1, base64.length),
        status: "pending",
        expires_on: args.expires_on ? String(args.expires_on) : null,
        uploaded_at: now(),
        verified_at: null,
        verified_by: null,
        rejection_reason: null,
        tags,
      };
      state.documents[docIndex] = replacement;
      mockDocumentBase64.set(replacement.id, base64);
      mockReplacedDocumentIds.add(old.id);
      if (old.owner_type === "candidate") {
        const candidate = state.candidates.find((item) => item.id === old.owner_id);
        if (candidate) {
          candidate.document_ids = candidate.document_ids.map((id) =>
            id === old.id ? replacement.id : id,
          );
        }
      }
      state.audit.push(
        makeAudit(state.audit.length, "document.replaced", "document", replacement.filename),
      );
      return replacement as T;
    }
    default:
      if (name === "repair_interrupted_restore") return [] as T;
      if (name === "stay_signed_in") {
        return { enabled: false, expires_at_ms: null, window_days: 90 } as T;
      }
      if (name === "set_stay_signed_in") {
        return { enabled: Boolean(args.enabled), expires_at_ms: null, window_days: 90 } as T;
      }
      throw { code: "E_UNKNOWN_COMMAND", message: `Unknown command: ${name}` };
  }
}
