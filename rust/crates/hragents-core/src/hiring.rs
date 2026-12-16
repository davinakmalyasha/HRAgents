use crate::error::{DomainError, DomainResult};
use crate::ids::{
    ApplicationId, AssessmentId, CandidateId, DocumentId, EvaluationId, JobId, OperatorId,
};
use crate::time::UtcInstant;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConsentStatus {
    Pending,
    Granted,
    Withdrawn,
    Expired,
}

impl ConsentStatus {
    pub fn permits_processing(self) -> bool {
        self == Self::Granted
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Draft,
    Open,
    Paused,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Job {
    pub id: JobId,
    pub title: String,
    pub org_unit: String,
    pub location: String,
    pub employment_type: String,
    pub status: JobStatus,
    pub openings: u16,
    pub rubric_id: Option<String>,
    pub created_at: UtcInstant,
    // — FPPK requisition (schema v27; defaults keep older payloads valid)
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub requisition_no: Option<String>,
    #[serde(default)]
    pub requested_by: Option<String>,
    #[serde(default)]
    pub justification: Option<String>,
    #[serde(default)]
    pub approved_by: Option<OperatorId>,
    #[serde(default)]
    pub approved_at: Option<UtcInstant>,
    #[serde(default)]
    pub posting_channels: Vec<String>,
    // — FAD absolute criteria (only configured criteria are checked)
    #[serde(default)]
    pub fad_required_majors: Vec<String>,
    #[serde(default)]
    pub fad_min_gpa_centi: Option<i64>,
    #[serde(default)]
    pub fad_min_experience_months: Option<i64>,
    #[serde(default)]
    pub fad_min_accreditation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Candidate {
    pub id: CandidateId,
    pub full_name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub source: String,
    pub headline: Option<String>,
    pub location: Option<String>,
    // — Structured profile / DCK fields (schema v27)
    #[serde(default)]
    pub major: Option<String>,
    #[serde(default)]
    pub university: Option<String>,
    #[serde(default)]
    pub accreditation: Option<String>,
    #[serde(default)]
    pub gpa_centi: Option<i64>,
    #[serde(default)]
    pub experience_months: Option<i64>,
    #[serde(default)]
    pub address: Option<String>,
    pub consent: ConsentStatus,
    pub document_ids: Vec<DocumentId>,
    pub created_at: UtcInstant,
}

impl Candidate {
    pub fn new(full_name: impl Into<String>, source: impl Into<String>, now: UtcInstant) -> Self {
        Self {
            id: CandidateId::new(),
            full_name: full_name.into(),
            email: None,
            phone: None,
            source: source.into(),
            headline: None,
            location: None,
            major: None,
            university: None,
            accreditation: None,
            gpa_centi: None,
            experience_months: None,
            address: None,
            consent: ConsentStatus::Pending,
            document_ids: Vec::new(),
            created_at: now,
        }
    }

    pub fn has_identity(&self) -> bool {
        self.email.is_some() || self.phone.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationStage {
    Imported,
    Screening,
    Review,
    Interview,
    Offer,
    Hired,
    Rejected,
    Withdrawn,
}

impl ApplicationStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Imported => "imported",
            Self::Screening => "screening",
            Self::Review => "review",
            Self::Interview => "interview",
            Self::Offer => "offer",
            Self::Hired => "hired",
            Self::Rejected => "rejected",
            Self::Withdrawn => "withdrawn",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Hired | Self::Rejected | Self::Withdrawn)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Application {
    pub id: ApplicationId,
    pub candidate_id: CandidateId,
    pub job_id: JobId,
    pub stage: ApplicationStage,
    pub priority: u8,
    pub created_at: UtcInstant,
    pub updated_at: UtcInstant,
    pub rejection_reason: Option<String>,
    pub rejected_by: Option<OperatorId>,
    /// Talent-pool archive flag (schema v27): a rejected/parked
    /// candidate kept as a reserve for future openings.
    #[serde(default)]
    pub talent_pool: bool,
    /// Joined candidate display name, populated only by list queries
    /// that join candidates (paging screens). None elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_name: Option<String>,
}

impl Application {
    pub fn new(candidate_id: CandidateId, job_id: JobId, now: UtcInstant) -> Self {
        Self {
            id: ApplicationId::new(),
            candidate_id,
            job_id,
            stage: ApplicationStage::Imported,
            priority: 0,
            created_at: now,
            updated_at: now,
            rejection_reason: None,
            rejected_by: None,
            talent_pool: false,
            candidate_name: None,
        }
    }

    pub fn advance(&mut self, to: ApplicationStage, now: UtcInstant) -> DomainResult<()> {
        if self.stage.is_terminal() {
            return Err(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed",
            ));
        }
        if matches!(to, ApplicationStage::Rejected | ApplicationStage::Withdrawn) {
            return Err(DomainError::validation(
                "E_DECISION_PATH",
                "use the decision operation for rejection or withdrawal",
            ));
        }
        if to == self.stage {
            return Ok(());
        }
        let order = [
            ApplicationStage::Imported,
            ApplicationStage::Screening,
            ApplicationStage::Review,
            ApplicationStage::Interview,
            ApplicationStage::Offer,
        ];
        let from_index = order.iter().position(|stage| *stage == self.stage);
        let to_index = order.iter().position(|stage| *stage == to);
        if !matches!((from_index, to_index), (Some(from), Some(to)) if to == from + 1) {
            return Err(DomainError::conflict(
                "E_STAGE_ORDER",
                "move an application one stage at a time; hired, rejected, and withdrawn use their decision paths",
            ));
        }
        self.stage = to;
        self.updated_at = now;
        Ok(())
    }

    /// Rejection is always a named-human decision with a reason. It is never
    /// automatic, and it is never executed by an agent.
    pub fn reject(
        &mut self,
        operator_id: OperatorId,
        reason: &str,
        now: UtcInstant,
    ) -> DomainResult<()> {
        if self.stage.is_terminal() {
            return Err(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed",
            ));
        }
        if reason.trim().chars().count() < 10 {
            return Err(DomainError::validation(
                "E_REJECT_REASON",
                "a rejection needs a reason of at least 10 characters",
            ));
        }
        self.stage = ApplicationStage::Rejected;
        self.rejection_reason = Some(reason.trim().to_owned());
        self.rejected_by = Some(operator_id);
        self.updated_at = now;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Dimension {
    pub key: String,
    pub label: String,
    pub weight_bp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Rubric {
    pub id: String,
    pub name: String,
    pub dimensions: Vec<Dimension>,
    /// Minimum score, in basis points, at which rejection becomes a gated
    /// decision that requires an explicit named-human sign-off.
    pub merit_floor_bp: i64,
    /// Extraction disagreement above this σ flags the evaluation for review.
    pub sigma_limit_bp: i64,
}

impl Rubric {
    pub fn validate(&self) -> DomainResult<()> {
        if self.dimensions.is_empty() {
            return Err(DomainError::validation(
                "E_RUBRIC_EMPTY",
                "a rubric needs at least one dimension",
            ));
        }
        let mut keys = BTreeSet::new();
        let mut total = 0_i64;
        for dimension in &self.dimensions {
            if dimension.key.trim().is_empty() {
                return Err(DomainError::validation(
                    "E_RUBRIC_KEY",
                    "every dimension needs a key",
                ));
            }
            if !keys.insert(dimension.key.as_str()) {
                return Err(DomainError::validation(
                    "E_RUBRIC_DUPLICATE",
                    format!("duplicate dimension {}", dimension.key),
                ));
            }
            if !(0..=10_000).contains(&dimension.weight_bp) {
                return Err(DomainError::validation(
                    "E_RUBRIC_WEIGHT",
                    "dimension weights are basis points between 0 and 10000",
                ));
            }
            total += dimension.weight_bp;
        }
        if total != 10_000 {
            return Err(DomainError::validation(
                "E_RUBRIC_WEIGHTS",
                format!("dimension weights must sum to 10000 bp, got {total}"),
            ));
        }
        if !(0..=10_000).contains(&self.merit_floor_bp) {
            return Err(DomainError::validation(
                "E_MERIT_FLOOR",
                "merit floor is a basis-point score between 0 and 10000",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Evidence {
    pub dimension: String,
    pub quote: String,
    pub source_document_id: DocumentId,
    /// 0–10000; how strongly the quote supports the dimension.
    pub confidence_bp: i64,
    pub page: Option<u32>,
}

impl Evidence {
    pub fn validate(&self) -> DomainResult<()> {
        if self.quote.trim().len() < 3 {
            return Err(DomainError::validation(
                "E_EVIDENCE_QUOTE",
                "evidence needs a quotable excerpt",
            ));
        }
        if !(0..=10_000).contains(&self.confidence_bp) {
            return Err(DomainError::validation(
                "E_EVIDENCE_CONFIDENCE",
                "evidence confidence is a basis point value between 0 and 10000",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RunScores {
    pub dimension_scores: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Evaluation {
    pub id: EvaluationId,
    pub application_id: ApplicationId,
    pub rubric_id: String,
    pub dimension_scores: BTreeMap<String, i64>,
    pub overall_bp: i64,
    pub sigma_bp: i64,
    pub runs: usize,
    pub evidence: Vec<Evidence>,
    pub flags: Vec<String>,
    pub created_at: UtcInstant,
}

impl Evaluation {
    /// Merge k extraction runs into one deterministic evaluation.
    ///
    /// Each dimension takes the **mean** of the runs; the overall score is the
    /// rubric-weighted sum of those means. σ is the population standard
    /// deviation of the per-run weighted totals, so it measures extraction
    /// disagreement rather than the final answer. This mirrors Python's
    /// `aggregate_runs`.
    pub fn from_runs(
        application_id: ApplicationId,
        rubric: &Rubric,
        runs: &[RunScores],
        evidence: Vec<Evidence>,
        now: UtcInstant,
    ) -> DomainResult<Self> {
        rubric.validate()?;
        if runs.is_empty() {
            return Err(DomainError::validation(
                "E_EVAL_NO_RUNS",
                "an evaluation needs at least one extraction run",
            ));
        }
        if runs.len() > 7 {
            return Err(DomainError::validation(
                "E_EVAL_TOO_MANY_RUNS",
                "at most seven extraction runs are merged",
            ));
        }
        for evidence in &evidence {
            evidence.validate()?;
        }

        let mut dimension_scores = BTreeMap::new();
        let mut mean_bp = BTreeMap::new();
        let n = runs.len() as f64;
        for dimension in &rubric.dimensions {
            let mut values = Vec::with_capacity(runs.len());
            for run in runs {
                let value = *run.dimension_scores.get(&dimension.key).ok_or_else(|| {
                    DomainError::validation(
                        "E_EVAL_MISSING_DIMENSION",
                        format!("run is missing dimension {}", dimension.key),
                    )
                })?;
                if !(0..=10_000).contains(&value) {
                    return Err(DomainError::validation(
                        "E_EVAL_RANGE",
                        format!("dimension {} is outside 0..=10000", dimension.key),
                    ));
                }
                values.push(value);
            }
            let mean = values.iter().map(|value| *value as f64).sum::<f64>() / n;
            dimension_scores.insert(dimension.key.clone(), round_half_even(mean));
            mean_bp.insert(dimension.key.clone(), mean);
        }

        // Python computes the weighted overall from the unrounded dimension
        // means, then rounds once. Rounding each dimension first changes ties.
        let weighted: f64 = rubric
            .dimensions
            .iter()
            .map(|dimension| mean_bp[&dimension.key] * (dimension.weight_bp as f64 / 10_000.0))
            .sum();
        let overall_bp = round_half_even(weighted);

        let per_run_totals: Vec<f64> = runs
            .iter()
            .map(|run| weighted_bp_f64(rubric, &run.dimension_scores))
            .collect::<DomainResult<_>>()?;
        let sigma_bp = round_half_even(population_stddev(&per_run_totals));

        let mut flags = Vec::new();
        if sigma_bp > rubric.sigma_limit_bp {
            flags.push("inconsistent_extraction".to_owned());
        }
        for dimension in &rubric.dimensions {
            let has_evidence = evidence.iter().any(|item| item.dimension == dimension.key);
            if !has_evidence {
                flags.push(format!("missing_evidence:{}", dimension.key));
            }
        }

        Ok(Self {
            id: EvaluationId::new(),
            application_id,
            rubric_id: rubric.id.clone(),
            dimension_scores,
            overall_bp,
            sigma_bp,
            runs: runs.len(),
            evidence,
            flags,
            created_at: now,
        })
    }

    pub fn meets_merit_floor(&self, rubric: &Rubric) -> bool {
        self.overall_bp >= rubric.merit_floor_bp
    }
}

fn weighted_bp_f64(rubric: &Rubric, scores: &BTreeMap<String, i64>) -> DomainResult<f64> {
    let mut total = 0.0_f64;
    for dimension in &rubric.dimensions {
        let score = *scores.get(&dimension.key).ok_or_else(|| {
            DomainError::validation(
                "E_EVAL_MISSING_DIMENSION",
                format!("scores are missing dimension {}", dimension.key),
            )
        })?;
        if !(0..=10_000).contains(&score) {
            return Err(DomainError::validation(
                "E_EVAL_RANGE",
                format!("dimension {} is outside 0..=10000", dimension.key),
            ));
        }
        total += score as f64 * (dimension.weight_bp as f64 / 10_000.0);
    }
    Ok(total)
}

fn population_stddev(values: &[f64]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let variance = values
        .iter()
        .map(|value| {
            let delta = value - mean;
            delta * delta
        })
        .sum::<f64>()
        / n;
    variance.sqrt()
}

fn round_half_even(value: f64) -> i64 {
    let floor = value.floor();
    let fraction = value - floor;
    let rounded = if fraction < 0.5 {
        floor
    } else if fraction > 0.5 {
        floor + 1.0
    } else if (floor as i64) % 2 == 0 {
        floor
    } else {
        floor + 1.0
    };
    rounded as i64
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum PolicyOutcome {
    /// Consent is missing or withdrawn: no processing, no outreach.
    Blocked { code: String, message: String },
    /// A human must read the case and decide.
    HumanReview,
    /// Score is at or above the merit floor. Rejection remains possible, but it
    /// requires a named human, a reason, and a sign-off.
    GatedRejection { requires_signoff: bool },
}

/// Deterministic policy over structured facts. No LLM and no randomness.
pub fn evaluate_policy(
    consent: ConsentStatus,
    evaluation: Option<&Evaluation>,
    rubric: &Rubric,
) -> PolicyOutcome {
    if !consent.permits_processing() {
        return PolicyOutcome::Blocked {
            code: "E_CONSENT_REQUIRED".to_owned(),
            message: "candidate consent is not granted; processing and messaging are blocked"
                .to_owned(),
        };
    }
    match evaluation {
        None => PolicyOutcome::HumanReview,
        Some(evaluation) if evaluation.meets_merit_floor(rubric) => PolicyOutcome::GatedRejection {
            requires_signoff: true,
        },
        Some(_) => PolicyOutcome::HumanReview,
    }
}

/// One absolute (FAD) criterion result. FAD never auto-rejects by
/// itself in this product: an unmet criterion blocks progression and
/// queues a named-human confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FadCheck {
    pub key: String,
    pub label: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FadReport {
    pub checks: Vec<FadCheck>,
    pub eligible: bool,
    pub complete: bool,
    pub configured: bool,
}

fn accreditation_rank(value: &str) -> i64 {
    match value.trim().to_ascii_lowercase().as_str() {
        "unggul" | "a" => 3,
        "baik sekali" | "b" => 2,
        "baik" | "c" => 1,
        _ => 0,
    }
}

/// Deterministic FAD evaluation over structured candidate facts vs the
/// job's configured absolute criteria. Unconfigured criteria are not
/// checked; configured-but-missing candidate data fails that check.
pub fn evaluate_fad(job: &Job, candidate: &Candidate) -> FadReport {
    let mut checks = Vec::new();
    let mut complete = true;
    if !job.fad_required_majors.is_empty() {
        let (passed, detail) = match &candidate.major {
            Some(major) if !major.trim().is_empty() => {
                let haystack = major.trim().to_ascii_lowercase();
                let hit = job
                    .fad_required_majors
                    .iter()
                    .any(|required| haystack.contains(&required.trim().to_ascii_lowercase()));
                (
                    hit,
                    if hit {
                        format!("jurusan {major} memenuhi kriteria")
                    } else {
                        format!(
                            "jurusan {major} di luar {}",
                            job.fad_required_majors.join(", ")
                        )
                    },
                )
            }
            _ => {
                complete = false;
                (false, "data jurusan belum ada".to_owned())
            }
        };
        checks.push(FadCheck {
            key: "major".to_owned(),
            label: "Jurusan sesuai".to_owned(),
            passed,
            detail,
        });
    }
    if let Some(min_gpa) = job.fad_min_gpa_centi {
        let (passed, detail) = match candidate.gpa_centi {
            Some(gpa) => (gpa >= min_gpa, format!("IPK {gpa} (syarat ≥ {min_gpa})")),
            None => {
                complete = false;
                (false, format!("data IPK belum ada (syarat ≥ {min_gpa})"))
            }
        };
        checks.push(FadCheck {
            key: "gpa".to_owned(),
            label: "IPK minimum".to_owned(),
            passed,
            detail,
        });
    }
    if let Some(required) = &job.fad_min_accreditation {
        let need = accreditation_rank(required);
        let (passed, detail) = match &candidate.accreditation {
            Some(value) if !value.trim().is_empty() => (
                accreditation_rank(value) >= need,
                format!("akreditasi {value} (syarat ≥ {required})"),
            ),
            _ => {
                complete = false;
                (
                    false,
                    format!("data akreditasi belum ada (syarat ≥ {required})"),
                )
            }
        };
        checks.push(FadCheck {
            key: "accreditation".to_owned(),
            label: "Akreditasi kampus".to_owned(),
            passed,
            detail,
        });
    }
    if let Some(min_months) = job.fad_min_experience_months {
        let (passed, detail) = match candidate.experience_months {
            Some(months) => (
                months >= min_months,
                format!("pengalaman {months} bulan (syarat ≥ {min_months})"),
            ),
            None => {
                complete = false;
                (
                    false,
                    format!("data pengalaman belum ada (syarat ≥ {min_months})"),
                )
            }
        };
        checks.push(FadCheck {
            key: "experience".to_owned(),
            label: "Pengalaman relevan".to_owned(),
            passed,
            detail,
        });
    }
    let eligible = checks.iter().all(|check| check.passed);
    FadReport {
        checks,
        eligible,
        complete,
        configured: !{
            job.fad_required_majors.is_empty()
                && job.fad_min_gpa_centi.is_none()
                && job.fad_min_experience_months.is_none()
                && job.fad_min_accreditation.is_none()
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DckField {
    pub key: String,
    pub label: String,
    pub present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DckReport {
    pub fields: Vec<DckField>,
    pub complete: bool,
}

/// DCK (Data Calon Karyawan) completeness over structured fields + CV.
pub fn dck_completeness(candidate: &Candidate, has_cv: bool) -> DckReport {
    let present = [
        (
            "full_name",
            "Nama lengkap",
            !candidate.full_name.trim().is_empty(),
        ),
        (
            "email",
            "Email",
            candidate
                .email
                .as_ref()
                .is_some_and(|v| !v.trim().is_empty()),
        ),
        (
            "phone",
            "Telepon",
            candidate
                .phone
                .as_ref()
                .is_some_and(|v| !v.trim().is_empty()),
        ),
        (
            "major",
            "Jurusan",
            candidate
                .major
                .as_ref()
                .is_some_and(|v| !v.trim().is_empty()),
        ),
        (
            "university",
            "Universitas",
            candidate
                .university
                .as_ref()
                .is_some_and(|v| !v.trim().is_empty()),
        ),
        ("gpa", "IPK", candidate.gpa_centi.is_some()),
        (
            "experience",
            "Pengalaman",
            candidate.experience_months.is_some(),
        ),
        (
            "address",
            "Alamat",
            candidate
                .address
                .as_ref()
                .is_some_and(|v| !v.trim().is_empty()),
        ),
        ("cv", "CV", has_cv),
    ];
    let fields = present
        .into_iter()
        .map(|(key, label, present)| DckField {
            key: key.to_owned(),
            label: label.to_owned(),
            present,
        })
        .collect::<Vec<_>>();
    let complete = fields.iter().all(|field| field.present);
    DckReport { fields, complete }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentKind {
    Psikotes,
    FinalReview,
}

/// A recorded assessment event: an external psikotes result (with an
/// optional HR override) or a D4E-style final review checklist. The
/// original result is never rewritten — overrides are separate flags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Assessment {
    pub id: AssessmentId,
    pub application_id: ApplicationId,
    pub kind: AssessmentKind,
    /// Where the result came from, e.g. "web_simulation", "external_provider", "hr_manual".
    pub source: String,
    pub external_ref: Option<String>,
    /// Dominant DISC bucket for psikotes, e.g. "D", "I", "S", "C".
    pub dominant_bucket: Option<String>,
    pub aptitude_bp: Option<i64>,
    pub passed_standard: Option<bool>,
    pub override_passed: bool,
    pub override_reason: Option<String>,
    /// FinalReview checklist JSON (documents_verified etc.); None for psikotes.
    pub payload_json: Option<String>,
    pub note: Option<String>,
    pub recorded_by: Option<OperatorId>,
    pub created_at: UtcInstant,
}

impl Assessment {
    pub fn effectively_passed(&self) -> bool {
        self.passed_standard.unwrap_or(false) || self.override_passed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecommendationBand {
    Recommend,
    Consider,
    NotRecommend,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Recommendation {
    pub band: RecommendationBand,
    pub combined_bp: Option<i64>,
    pub reasons: Vec<String>,
}

/// Deterministic 3-point recommendation derived from HUMAN facts only
/// (CV evaluation score, human interview aggregate, FAD eligibility,
/// psikotes outcome). The model never issues this band.
pub fn recommendation_band(
    cv_bp: Option<i64>,
    interview_weighted_centi: Option<i64>,
    fad_eligible: bool,
    assessment_blocked: bool,
) -> Recommendation {
    let mut reasons = Vec::new();
    if !fad_eligible {
        reasons.push("fad_not_met".to_owned());
    }
    if assessment_blocked {
        reasons.push("psikotes_failed".to_owned());
    }
    let interview_bp = interview_weighted_centi.map(|centi| centi * 20);
    let combined_bp = match (cv_bp, interview_bp) {
        (Some(cv), Some(iv)) => Some((cv * 2 + iv * 3) / 5),
        (Some(cv), None) => Some(cv),
        (None, Some(iv)) => Some(iv),
        (None, None) => None,
    };
    let band = if !reasons.is_empty() {
        RecommendationBand::NotRecommend
    } else {
        match combined_bp {
            Some(score) if score >= 7_500 => RecommendationBand::Recommend,
            Some(score) if score >= 5_500 => RecommendationBand::Consider,
            Some(_) => RecommendationBand::NotRecommend,
            None => {
                reasons.push("no_evidence".to_owned());
                RecommendationBand::NotRecommend
            }
        }
    };
    Recommendation {
        band,
        combined_bp,
        reasons,
    }
}

/// Profile fields auto-filled from raw CV text (DCK auto-fill). Every
/// field is optional: only evidence present in the text is returned,
/// and the service only fills fields the candidate is missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CvProfile {
    pub email: Option<String>,
    pub phone: Option<String>,
    pub major: Option<String>,
    pub university: Option<String>,
    pub accreditation: Option<String>,
    pub gpa_centi: Option<i64>,
    pub experience_months: Option<i64>,
    pub address: Option<String>,
}

fn ascii_lower(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect()
}

fn strip_label<'a>(line: &'a str, labels: &[&str]) -> Option<&'a str> {
    // ASCII-only lowercasing preserves byte indexes into the original line
    // (Unicode lowercase can change byte lengths, e.g. İ).
    let lower = ascii_lower(line);
    for label in labels {
        for needle in [
            format!("{label}:"),
            format!("{label} :"),
            format!("{label} "),
        ] {
            if let Some(index) = lower.find(&needle) {
                return Some(line[index + needle.len()..].trim());
            }
        }
    }
    None
}

fn clean_value(raw: &str) -> Option<String> {
    let cut = raw
        .split(['|', '\n', ';'])
        .next()
        .unwrap_or(raw)
        .trim()
        .trim_matches(|c: char| c == ',' || c == '.' || c == '-' || c == ':' || c == ' ')
        .trim();
    (!cut.is_empty() && cut.len() <= 120).then(|| cut.to_owned())
}

fn parse_decimal_centi(token: &str) -> Option<i64> {
    let cleaned: String = token
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    let normalized = if cleaned.contains(',') && !cleaned.contains('.') {
        cleaned.replace(',', ".")
    } else {
        cleaned.replacen(',', "", 1)
    };
    // Trailing sentence punctuation ("IPK 3.75.") is not part of the number.
    let normalized = normalized.trim_end_matches(['.', ',']);
    if normalized.is_empty() {
        return None;
    }
    let value: f64 = normalized.parse().ok()?;
    if !(0.0..=4.0).contains(&value) {
        return None;
    }
    Some((value * 100.0).round() as i64)
}

fn extract_email_token(text: &str) -> Option<String> {
    text.split_whitespace()
        .flat_map(|raw| {
            raw.split(|character: char| {
                matches!(
                    character,
                    ':' | ',' | ';' | '<' | '>' | '(' | ')' | '[' | ']' | '"' | '|' | '/'
                )
            })
        })
        .map(|token| {
            token.trim_matches(|character: char| {
                !character.is_ascii_alphanumeric()
                    && character != '@'
                    && character != '.'
                    && character != '_'
                    && character != '-'
                    && character != '+'
            })
        })
        .find(|token| {
            token.len() >= 5
                && token.matches('@').count() == 1
                && token
                    .split('@')
                    .nth(1)
                    .is_some_and(|domain| domain.contains('.') && !domain.starts_with('.'))
        })
        .map(str::to_owned)
}

fn extract_phone_token(text: &str) -> Option<String> {
    let is_phone_char = |c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '(' | ')' | '.');
    let check = |run: &[String]| -> Option<String> {
        if run.is_empty() {
            return None;
        }
        let joined = run.join(" ");
        let compact: String = run.join("");
        let trimmed = compact.trim_matches(|c: char| !c.is_ascii_digit() && c != '+');
        let digits: String = trimmed.chars().filter(char::is_ascii_digit).collect();
        // Indonesian mobile forms: 08…, 628…, or +62 8… (spaced or not).
        let indonesian = (9..=15).contains(&digits.len())
            && (digits.starts_with("08")
                || digits.starts_with("628")
                || (digits.starts_with("62") && trimmed.starts_with("+62")));
        indonesian.then_some(joined)
    };
    for line in text.lines() {
        let mut run: Vec<String> = Vec::new();
        for raw_token in line.split_whitespace() {
            // Labels may be glued to the number ("Telepon:+62812…"); keep
            // only the phone-character segment inside each whitespace token.
            let segment = raw_token
                .split(|c: char| !is_phone_char(c))
                .find(|part| part.chars().any(|c| c.is_ascii_digit()));
            match segment {
                Some(part) => {
                    if raw_token
                        .chars()
                        .any(|c| c.is_ascii_alphabetic() || c == ':' || c == ',')
                        && !run.is_empty()
                        && let Some(found) = check(&run)
                    {
                        return Some(found);
                    }
                    run.push(part.to_owned());
                }
                None => {
                    if let Some(found) = check(&run) {
                        return Some(found);
                    }
                    run.clear();
                }
            }
        }
        if let Some(found) = check(&run) {
            return Some(found);
        }
    }
    None
}

fn parse_experience_months(line: &str) -> Option<i64> {
    // "3 tahun 6 bulan pengalaman" / "Pengalaman kerja: 2 tahun" /
    // "3 years 6 months experience" — sums the first year/month pair.
    let lower = line.to_lowercase();
    let mut total = 0_i64;
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    for (index, token) in tokens.iter().enumerate() {
        let number: Option<i64> = token
            .trim_matches(|c: char| !c.is_ascii_digit())
            .parse()
            .ok();
        let Some(number) = number else { continue };
        let next = tokens.get(index + 1).copied().unwrap_or("");
        if next.starts_with("tahun") || next.starts_with("year") {
            total += number.saturating_mul(12);
        } else if next.starts_with("bulan") || next.starts_with("month") {
            total += number;
        }
    }
    (total > 0 && total <= 600).then_some(total)
}

/// Deterministic CV → DCK profile extraction. Labels win ("Alamat:",
/// "Jurusan:", "Program Studi:", "IPK"/"GPA", "Akreditasi", "Pengalaman");
/// university/major otherwise come from the education line naming a
/// campus. No model involved; unavailable fields stay `None`.
pub fn parse_cv_profile(text: &str) -> CvProfile {
    let mut profile = CvProfile {
        email: extract_email_token(text),
        phone: extract_phone_token(text),
        ..CvProfile::default()
    };
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    for line in &lines {
        if line.is_empty() {
            continue;
        }
        let lower_line = ascii_lower(line);
        if profile.gpa_centi.is_none() && (lower_line.contains("ipk") || lower_line.contains("gpa"))
        {
            for token in line.split_whitespace() {
                if let Some(value) = parse_decimal_centi(token) {
                    profile.gpa_centi = Some(value);
                    break;
                }
            }
        }
        if profile.major.is_none() {
            profile.major = strip_label(line, &["jurusan", "program studi", "prodi", "major"])
                .and_then(clean_value);
        }
        if profile.accreditation.is_none() {
            profile.accreditation =
                strip_label(line, &["akreditasi", "accreditation"]).and_then(|raw| {
                    let word = raw
                        .split(|c: char| !c.is_alphabetic() && c != ' ')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_lowercase();
                    match word.as_str() {
                        "unggul" => Some("Unggul".to_owned()),
                        "a" => Some("A".to_owned()),
                        "b" => Some("B".to_owned()),
                        "c" => Some("C".to_owned()),
                        _ => {
                            let lower_word = raw.to_lowercase();
                            if lower_word.starts_with("baik sekali") {
                                Some("Baik Sekali".to_owned())
                            } else if lower_word.starts_with("baik") {
                                Some("Baik".to_owned())
                            } else {
                                None
                            }
                        }
                    }
                });
        }
        if profile.experience_months.is_none()
            && (lower_line.contains("pengalaman") || lower_line.contains("experience"))
        {
            profile.experience_months = parse_experience_months(line);
        }
        if profile.university.is_none()
            && (lower_line.contains("universitas")
                || lower_line.contains("institut ")
                || lower_line.contains("sekolah tinggi")
                || lower_line.contains("politeknik"))
        {
            // "Universitas: Universitas Indonesia" — strip a leading label
            // before locating the campus name, without mangling
            // "S1 Informatika - Universitas Indonesia".
            let mut campus_line = *line;
            for prefix in [
                "universitas:",
                "universitas :",
                "institut:",
                "institut :",
                "sekolah tinggi:",
                "sekolah tinggi :",
                "politeknik:",
                "politeknik :",
            ] {
                if lower_line.starts_with(prefix) {
                    campus_line = line[prefix.len()..].trim();
                    break;
                }
            }
            let campus_lower = ascii_lower(campus_line);
            let marker = ["universitas", "institut", "sekolah tinggi", "politeknik"]
                .iter()
                .find_map(|needle| campus_lower.find(needle));
            if let Some(index) = marker {
                let rest = &campus_line[index..];
                let university = rest
                    .split(['|', ',', ';', '\n', '('])
                    .next()
                    .unwrap_or(rest)
                    .trim();
                if university.len() >= 4 {
                    profile.university = Some(university.to_owned());
                }
                if profile.major.is_none() {
                    let before = campus_line[..index].trim();
                    let candidate = before
                        .trim_start_matches(['-', '—', ',', ' '])
                        .trim_end_matches(['-', '—', ',', ' ']);
                    let mut candidate = candidate.to_owned();
                    for prefix in [
                        "s1 ", "s-1 ", "sarjana ", "d3 ", "d-3 ", "diploma ", "s.kom ", "s.t. ",
                    ] {
                        if candidate.to_lowercase().starts_with(prefix) {
                            candidate = candidate[prefix.len()..].trim().to_owned();
                        }
                    }
                    if candidate.len() >= 3 && candidate.len() <= 60 {
                        profile.major = Some(candidate);
                    }
                }
            }
        }
        if profile.address.is_none() {
            let label = line.to_lowercase();
            let is_email_label = label.contains("alamat email")
                || label.contains("alamat surel")
                || label.contains("email address");
            if !is_email_label {
                profile.address = strip_label(line, &["alamat", "address", "domisili"])
                    .filter(|rest| !rest.starts_with('@') && !rest.contains('@'))
                    .and_then(clean_value);
            }
        }
    }
    profile
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rubric() -> Rubric {
        Rubric {
            id: "engineering-v1".into(),
            name: "Engineering".into(),
            dimensions: vec![
                Dimension {
                    key: "skills".into(),
                    label: "Skills".into(),
                    weight_bp: 6_000,
                },
                Dimension {
                    key: "impact".into(),
                    label: "Impact".into(),
                    weight_bp: 4_000,
                },
            ],
            merit_floor_bp: 6_000,
            sigma_limit_bp: 500,
        }
    }

    fn run(skills: i64, impact: i64) -> RunScores {
        RunScores {
            dimension_scores: BTreeMap::from([
                ("skills".into(), skills),
                ("impact".into(), impact),
            ]),
        }
    }

    fn now() -> UtcInstant {
        UtcInstant::from_millis(1_760_000_000_000).unwrap()
    }

    #[test]
    fn weighted_score_is_deterministic() {
        let evaluation = Evaluation::from_runs(
            ApplicationId::new(),
            &rubric(),
            &[run(8_000, 6_000), run(8_000, 6_000), run(8_000, 6_000)],
            vec![],
            now(),
        )
        .unwrap();
        assert_eq!(evaluation.overall_bp, 7_200);
        assert_eq!(evaluation.sigma_bp, 0);
        assert_eq!(evaluation.dimension_scores["skills"], 8_000);
    }

    #[test]
    fn sigma_flags_inconsistent_extraction() {
        let evaluation = Evaluation::from_runs(
            ApplicationId::new(),
            &rubric(),
            &[run(9_000, 9_000), run(4_000, 4_000)],
            vec![],
            now(),
        )
        .unwrap();
        assert!(evaluation.sigma_bp > 500);
        assert!(
            evaluation
                .flags
                .iter()
                .any(|flag| flag == "inconsistent_extraction")
        );
    }

    #[test]
    fn consent_blocks_processing() {
        let outcome = evaluate_policy(ConsentStatus::Withdrawn, None, &rubric());
        assert!(matches!(outcome, PolicyOutcome::Blocked { .. }));
    }

    #[test]
    fn high_score_rejection_requires_signoff_not_automation() {
        let evaluation = Evaluation::from_runs(
            ApplicationId::new(),
            &rubric(),
            &[run(9_000, 9_000)],
            vec![],
            now(),
        )
        .unwrap();
        let outcome = evaluate_policy(ConsentStatus::Granted, Some(&evaluation), &rubric());
        assert_eq!(
            outcome,
            PolicyOutcome::GatedRejection {
                requires_signoff: true
            }
        );
    }

    #[test]
    fn cv_profile_parser_extracts_labelled_indonesian_fields() {
        let cv = "Budi Santoso\nEmail: budi.santoso@example.co.id\nTelepon: +62 812-3456-7890\n\
                  Alamat: Jl. Merdeka No. 10, Bandung\nJurusan: Teknik Informatika\n\
                  Universitas: Universitas Indonesia (Akreditasi: Unggul)\nIPK: 3.75 / 4.00\n\
                  Pengalaman kerja: 3 tahun 6 bulan sebagai backend engineer.";
        let profile = parse_cv_profile(cv);
        assert_eq!(profile.email.as_deref(), Some("budi.santoso@example.co.id"));
        assert_eq!(profile.phone.as_deref(), Some("+62 812-3456-7890"));
        assert_eq!(
            profile.address.as_deref(),
            Some("Jl. Merdeka No. 10, Bandung")
        );
        assert_eq!(profile.major.as_deref(), Some("Teknik Informatika"));
        assert!(
            profile
                .university
                .as_deref()
                .is_some_and(|value| value.contains("Universitas Indonesia"))
        );
        assert_eq!(profile.accreditation.as_deref(), Some("Unggul"));
        assert_eq!(profile.gpa_centi, Some(375));
        assert_eq!(profile.experience_months, Some(42));
    }

    #[test]
    fn cv_profile_parser_education_line_and_english_forms() {
        let cv = "Ayu Lestari — Finance & Operations\nayu@example.com | 0812 3456 7890\n\
                  S1 Akuntansi, Universitas Padjadjaran — Akreditasi A\nGPA 3,40\n\
                  Experience: 2 years 6 months in AP/AR.";
        let profile = parse_cv_profile(cv);
        assert_eq!(profile.email.as_deref(), Some("ayu@example.com"));
        assert_eq!(profile.phone.as_deref(), Some("0812 3456 7890"));
        assert_eq!(profile.major.as_deref(), Some("Akuntansi"));
        assert!(
            profile
                .university
                .as_deref()
                .is_some_and(|value| value.starts_with("Universitas Padjadjaran"))
        );
        assert_eq!(profile.accreditation.as_deref(), Some("A"));
        assert_eq!(profile.gpa_centi, Some(340));
        assert_eq!(profile.experience_months, Some(30));
    }

    #[test]
    fn cv_profile_parser_never_invents_or_misreads_email_labels() {
        let profile =
            parse_cv_profile("Curriculum Vitae\nAlamat email: someone@example.com\nTahun 2021.");
        assert_eq!(profile.email.as_deref(), Some("someone@example.com"));
        assert_eq!(profile.address, None);
        assert_eq!(profile.phone, None);
        assert_eq!(profile.gpa_centi, None);
        assert_eq!(profile.experience_months, None);
        assert_eq!(profile.major, None);
        assert_eq!(profile.university, None);
    }

    #[test]
    fn cv_profile_rejects_out_of_range_gpa_and_foreign_phones() {
        let profile = parse_cv_profile("IPK 5.00\nTelepon: +1 415 555 2671");
        assert_eq!(profile.gpa_centi, None);
        assert_eq!(profile.phone, None);
    }

    #[test]
    fn rejection_needs_reason_and_named_operator() {
        let mut application = Application::new(CandidateId::new(), JobId::new(), now());
        assert!(application.reject(OperatorId::new(), "no", now()).is_err());
        application
            .reject(
                OperatorId::new(),
                "lacks the required on-call experience",
                now(),
            )
            .unwrap();
        assert_eq!(application.stage, ApplicationStage::Rejected);
    }
}
