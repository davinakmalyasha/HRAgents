use crate::error::{DomainError, DomainResult};
use crate::ids::{
    ApplicationId, AssessmentId, CandidateId, DocumentId, EvaluationId, JobId, OperatorId,
};
use crate::time::{BusinessDate, UtcInstant};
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
    // Job-board syndication expiry (schema v31; the last day the posting
    // may be syndicated — generators drop it the day after).
    #[serde(default)]
    pub expires_on: Option<BusinessDate>,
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

// ── Job-board syndication feeds ─────────────────────────────────────────────
//
// Pure, deterministic generators for external job boards. Only `Open`
// jobs are ever syndicated — the same publish gate as FPPK opening:
// Draft, Paused, and Closed jobs never appear in any feed, and a single
// posting JSON-LD requested for a non-Open job is an error. Same inputs
// always produce byte-identical outputs: eligible jobs are sorted by
// job id (title/org/location/type/created_at break ties), no hash-map
// iteration reaches the output, and every timestamp comes from the jobs
// or the config — never from the host clock.
//
// `Job` currently has no expiry column, so per-job expiry is supplied
// by the caller through `JobBoardConfig::job_expiry` (filled later from
// the posting expiry when persistence lands). A job whose expiry is
// before the generated business date is excluded; expiry on the
// generated date itself is still included (that date is its last day).
// With no expiry supplied, feeds simply omit expiry fields — data is
// never invented. Internal FPPK/FAD fields (requisition, justification,
// approver, rubric, criteria) are never emitted.

/// Format identifier of the generic JSON job-board feed.
pub const JSON_JOB_BOARD_FORMAT: &str = "hragents-job-boards/1";
/// Format identifier of a career-web applications export file.
pub const WEB_APPLICATIONS_FORMAT: &str = "hragents-web-applications/1";
/// Maximum length of a board source tag (see `validate_board_source_tag`).
pub const MAX_BOARD_SOURCE_TAG_LEN: usize = 32;
/// Maximum length of the company display name used in feeds.
pub const MAX_BOARD_COMPANY_NAME_LEN: usize = 200;

/// Board endpoint settings shared by every feed generator.
///
/// `apply_base_url` is the public careers-site base, e.g.
/// `https://careers.example.com` or `https://example.com/careers`.
/// It must be https, or http only for a loopback host (local dev).
/// `source_tag` identifies the board in apply URLs (`utm_source`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JobBoardConfig {
    pub apply_base_url: String,
    pub source_tag: String,
    pub generated_at: UtcInstant,
    /// Optional per-job expiry dates keyed by job id (see section note).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub job_expiry: BTreeMap<JobId, BusinessDate>,
}

impl JobBoardConfig {
    pub fn new(
        apply_base_url: impl Into<String>,
        source_tag: impl Into<String>,
        generated_at: UtcInstant,
    ) -> Self {
        Self {
            apply_base_url: apply_base_url.into(),
            source_tag: source_tag.into(),
            generated_at,
            job_expiry: BTreeMap::new(),
        }
    }

    pub fn with_job_expiry(mut self, job_id: JobId, expires_on: BusinessDate) -> Self {
        self.job_expiry.insert(job_id, expires_on);
        self
    }

    /// Reject unusable board settings before any feed is generated.
    pub fn validate(&self) -> DomainResult<()> {
        normalize_apply_base_url(&self.apply_base_url)?;
        validate_board_source_tag(&self.source_tag)
    }

    fn expiry_for(&self, job_id: JobId) -> Option<BusinessDate> {
        self.job_expiry.get(&job_id).copied()
    }

    fn generated_date(&self) -> BusinessDate {
        self.generated_at.business_date()
    }
}

/// A board source tag is 1–32 chars of lowercase ASCII letters, digits,
/// and single dashes, starting and ending with a letter or digit
/// (`indeed-xml`, `google-jobs`, `board2`). Anything else is rejected
/// rather than normalised, so misconfiguration fails loudly.
pub fn validate_board_source_tag(tag: &str) -> DomainResult<()> {
    let valid = !tag.is_empty()
        && tag.chars().count() <= MAX_BOARD_SOURCE_TAG_LEN
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && tag
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && tag
            .bytes()
            .last()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && !tag.contains("--");
    if valid {
        Ok(())
    } else {
        Err(DomainError::validation(
            "E_BOARD_SOURCE_TAG",
            "board source tag must be 1-32 chars of lowercase letters, digits, and single dashes, starting and ending with a letter or digit",
        ))
    }
}

fn is_loopback_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[') {
        // Bracketed IPv6 literal; the only documented loopback form.
        return inner
            .strip_suffix(']')
            .is_some_and(|addr| addr.eq_ignore_ascii_case("::1"));
    }
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    // 127.0.0.0/8, the whole IPv4 loopback block.
    let mut octets = host.split('.');
    octets.next().is_some_and(|first| first == "127")
        && octets.clone().count() == 3
        && octets.all(|octet| {
            !octet.is_empty()
                && octet.len() <= 3
                && octet.bytes().all(|byte| byte.is_ascii_digit())
                && octet.parse::<u32>().is_ok_and(|value| value <= 255)
        })
}

fn split_host_port(authority: &str) -> Option<(&str, Option<&str>)> {
    let port_ok = |port: &str| {
        !port.is_empty()
            && port.bytes().all(|byte| byte.is_ascii_digit())
            && port
                .parse::<u32>()
                .is_ok_and(|value| (1..=65535).contains(&value))
    };
    if authority.starts_with('[') {
        let close = authority.find(']')?;
        let host = &authority[..close + 1];
        return match authority[close + 1..].strip_prefix(':') {
            None if authority[close + 1..].is_empty() => Some((host, None)),
            Some(port) if port_ok(port) => Some((host, Some(port))),
            _ => None,
        };
    }
    if authority.matches(':').count() > 1 {
        return None;
    }
    match authority.split_once(':') {
        Some((host, port)) if port_ok(port) => Some((host, Some(port))),
        Some(_) => None,
        None => Some((authority, None)),
    }
}

fn validate_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[') {
        return inner.strip_suffix(']').is_some_and(|addr| {
            !addr.is_empty()
                && addr
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'))
        });
    }
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && !host.contains("..")
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

/// Validate and normalise an apply base URL: scheme lowercased, trailing
/// path slashes stripped, path preserved. The base must be https, or
/// plain http only for a loopback host (`localhost`, `127.0.0.0/8`,
/// `[::1]`). Queries, fragments, backslashes, whitespace/control
/// characters, and userinfo are rejected so the documented apply-URL
/// scheme can always be appended unambiguously.
pub fn normalize_apply_base_url(base: &str) -> DomainResult<String> {
    let reject = |message: &str| DomainError::validation("E_BOARD_BASE_URL", message.to_owned());
    let trimmed = base.trim();
    if trimmed.is_empty() {
        return Err(reject("apply base URL is empty"));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(reject(
            "apply base URL must not contain whitespace or control characters",
        ));
    }
    if trimmed.contains(['?', '#', '\\']) {
        return Err(reject(
            "apply base URL must not contain a query, fragment, or backslash",
        ));
    }
    let (scheme_raw, rest) = trimmed
        .split_once("://")
        .ok_or_else(|| reject("apply base URL must start with https://"))?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(reject(
            "apply base URL scheme must be https (or http for loopback hosts only)",
        ));
    }
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, format!("/{path}")),
        None => (rest, String::new()),
    };
    if authority.is_empty() {
        return Err(reject("apply base URL has no host"));
    }
    if authority.contains('@') {
        return Err(reject("apply base URL must not contain userinfo"));
    }
    let (host, _) = split_host_port(authority)
        .ok_or_else(|| reject("apply base URL host or port is invalid"))?;
    if !validate_host(host) {
        return Err(reject("apply base URL host is invalid"));
    }
    if scheme == "http" && !is_loopback_host(host) {
        return Err(reject(
            "plain http apply base URLs are only allowed for loopback hosts (localhost, 127.0.0.0/8, ::1)",
        ));
    }
    Ok(format!(
        "{scheme}://{authority}{}",
        path.trim_end_matches('/')
    ))
}

/// Build the public apply URL for one job on one board:
/// `{normalised_base}/jobs/{job_id}?utm_source={board_source}`.
/// The source tag is validated against the allowlist (see
/// `validate_board_source_tag`) and the base against
/// `normalize_apply_base_url`; neither is silently repaired.
pub fn build_apply_url(job_id: JobId, board_source: &str, base: &str) -> DomainResult<String> {
    validate_board_source_tag(board_source)?;
    let base = normalize_apply_base_url(base)?;
    Ok(format!("{base}/jobs/{job_id}?utm_source={board_source}"))
}

/// The jobs a feed may contain: status `Open` and not expired at the
/// generated date, sorted by job id with deterministic tie-breakers so
/// input order never affects the output bytes.
pub fn eligible_syndication_jobs<'a>(jobs: &'a [Job], config: &JobBoardConfig) -> Vec<&'a Job> {
    let generated = config.generated_date();
    let mut eligible: Vec<&Job> = jobs
        .iter()
        .filter(|job| {
            job.status == JobStatus::Open
                && config
                    .expiry_for(job.id)
                    .is_none_or(|expiry| expiry >= generated)
        })
        .collect();
    eligible.sort_by(|a, b| {
        (
            a.id,
            &a.title,
            &a.org_unit,
            &a.location,
            &a.employment_type,
            a.created_at,
        )
            .cmp(&(
                b.id,
                &b.title,
                &b.org_unit,
                &b.location,
                &b.employment_type,
                b.created_at,
            ))
    });
    eligible
}

fn ensure_syndicatable(job: &Job, config: &JobBoardConfig) -> DomainResult<()> {
    if job.status != JobStatus::Open {
        return Err(DomainError::validation(
            "E_BOARD_JOB_NOT_OPEN",
            "only open jobs may be syndicated",
        ));
    }
    if config
        .expiry_for(job.id)
        .is_some_and(|expiry| expiry < config.generated_date())
    {
        return Err(DomainError::validation(
            "E_BOARD_JOB_EXPIRED",
            "expired jobs may not be syndicated",
        ));
    }
    Ok(())
}

fn validate_company_name(company: &str) -> DomainResult<String> {
    let trimmed = company.trim();
    if trimmed.is_empty() {
        return Err(DomainError::validation(
            "E_BOARD_COMPANY",
            "company display name is empty",
        ));
    }
    if trimmed.chars().count() > MAX_BOARD_COMPANY_NAME_LEN {
        return Err(DomainError::validation(
            "E_BOARD_COMPANY",
            "company display name is too long",
        ));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(DomainError::validation(
            "E_BOARD_COMPANY",
            "company display name must be a single line without control characters",
        ));
    }
    Ok(trimmed.to_owned())
}

fn prepare_feed_inputs<'a>(
    jobs: &'a [Job],
    company: &str,
    config: &JobBoardConfig,
) -> DomainResult<(String, String, Vec<&'a Job>)> {
    config.validate()?;
    Ok((
        validate_company_name(company)?,
        normalize_apply_base_url(&config.apply_base_url)?,
        eligible_syndication_jobs(jobs, config),
    ))
}

/// Escape text for XML element content. No CDATA is ever emitted:
/// `>` is always escaped to `&gt;`, so the CDATA terminator `]]>`
/// can never appear verbatim and break parsing. All five markup
/// characters are entity-escaped, and XML-1.0-forbidden C0 control
/// characters (except tab, LF, CR) are dropped.
fn xml_escape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn date_only(instant: UtcInstant) -> String {
    instant.datetime().format("%Y-%m-%d").to_string()
}

fn rfc822(instant: UtcInstant) -> String {
    instant
        .datetime()
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string()
}

/// Indeed-compatible XML feed: a `<source>` document whose `<job>`
/// elements carry title, company, location, job_type, date_posted
/// (YYYY-MM-DD in UTC), expire_date when an expiry was supplied,
/// description, and the attributed apply_url. An empty eligible set
/// yields a valid `<source>` with no `<job>` children.
pub fn indeed_xml_feed(
    jobs: &[Job],
    company: &str,
    config: &JobBoardConfig,
) -> DomainResult<String> {
    let (company, base, eligible) = prepare_feed_inputs(jobs, company, config)?;
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<source>\n");
    out.push_str(&format!(
        "  <publisher>{}</publisher>\n",
        xml_escape_text(&company)
    ));
    out.push_str(&format!("  <link>{}</link>\n", xml_escape_text(&base)));
    out.push_str(&format!(
        "  <lastBuildDate>{}</lastBuildDate>\n",
        rfc822(config.generated_at)
    ));
    for job in &eligible {
        let apply_url = build_apply_url(job.id, &config.source_tag, &base)?;
        out.push_str("  <job>\n");
        out.push_str(&format!(
            "    <title>{}</title>\n",
            xml_escape_text(&job.title)
        ));
        out.push_str(&format!(
            "    <company>{}</company>\n",
            xml_escape_text(&company)
        ));
        out.push_str(&format!(
            "    <location>{}</location>\n",
            xml_escape_text(&job.location)
        ));
        out.push_str(&format!(
            "    <job_type>{}</job_type>\n",
            xml_escape_text(&job.employment_type)
        ));
        out.push_str(&format!(
            "    <date_posted>{}</date_posted>\n",
            date_only(job.created_at)
        ));
        if let Some(expiry) = config.expiry_for(job.id) {
            out.push_str(&format!("    <expire_date>{expiry}</expire_date>\n"));
        }
        out.push_str(&format!(
            "    <description>{}</description>\n",
            xml_escape_text(job.description.as_deref().unwrap_or(""))
        ));
        out.push_str(&format!(
            "    <apply_url>{}</apply_url>\n",
            xml_escape_text(&apply_url)
        ));
        out.push_str("  </job>\n");
    }
    out.push_str("</source>\n");
    Ok(out)
}

#[derive(Serialize)]
struct JsonBoardFeed {
    format: &'static str,
    generated_at: String,
    company: String,
    source_tag: String,
    count: usize,
    jobs: Vec<JsonBoardJob>,
}

#[derive(Serialize)]
struct JsonBoardJob {
    id: String,
    title: String,
    org_unit: String,
    location: String,
    employment_type: String,
    openings: u16,
    description: String,
    apply_url: String,
    date_posted: String,
    expires_on: Option<String>,
}

/// Generic JSON feed (`hragents-job-boards/1`). Jobs are sorted by id
/// regardless of input order. Only fields that exist on `Job` are
/// emitted; `description` is `""` when the job has none, `expires_on`
/// is `null` unless the caller supplied an expiry, and `date_posted`
/// is the full RFC 3339 instant. An empty eligible set yields
/// `"jobs": []` with `"count": 0`.
pub fn job_board_json_feed(
    jobs: &[Job],
    company: &str,
    config: &JobBoardConfig,
) -> DomainResult<String> {
    let (company, base, eligible) = prepare_feed_inputs(jobs, company, config)?;
    let mut entries = Vec::with_capacity(eligible.len());
    for job in &eligible {
        entries.push(JsonBoardJob {
            id: job.id.to_string(),
            title: job.title.clone(),
            org_unit: job.org_unit.clone(),
            location: job.location.clone(),
            employment_type: job.employment_type.clone(),
            openings: job.openings,
            description: job.description.clone().unwrap_or_default(),
            apply_url: build_apply_url(job.id, &config.source_tag, &base)?,
            date_posted: job.created_at.to_string(),
            expires_on: config.expiry_for(job.id).map(|expiry| expiry.to_string()),
        });
    }
    let count = entries.len();
    let feed = JsonBoardFeed {
        format: JSON_JOB_BOARD_FORMAT,
        generated_at: config.generated_at.to_string(),
        company,
        source_tag: config.source_tag.clone(),
        count,
        jobs: entries,
    };
    let mut rendered = serde_json::to_string_pretty(&feed).map_err(|err| {
        DomainError::invariant(format!("job-board JSON feed failed to serialize: {err}"))
    })?;
    rendered.push('\n');
    Ok(rendered)
}

/// RSS 2.0 feed for small boards: one channel, items sorted by job id,
/// RFC 822 dates from `created_at` (item `pubDate`) and the config's
/// `generated_at` (`lastBuildDate`). An item description falls back to
/// the job's existing title/org/location when it has no description.
pub fn rss_feed(jobs: &[Job], company: &str, config: &JobBoardConfig) -> DomainResult<String> {
    let (company, base, eligible) = prepare_feed_inputs(jobs, company, config)?;
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\">\n  <channel>\n",
    );
    out.push_str(&format!(
        "    <title>{} Jobs</title>\n",
        xml_escape_text(&company)
    ));
    out.push_str(&format!("    <link>{}</link>\n", xml_escape_text(&base)));
    out.push_str(&format!(
        "    <description>Open roles at {}</description>\n",
        xml_escape_text(&company)
    ));
    out.push_str(&format!(
        "    <lastBuildDate>{}</lastBuildDate>\n",
        rfc822(config.generated_at)
    ));
    out.push_str("    <generator>HRAgents job-board syndication</generator>\n");
    for job in &eligible {
        let apply_url = build_apply_url(job.id, &config.source_tag, &base)?;
        let description = match job.description.as_deref() {
            Some(text) if !text.trim().is_empty() => text.to_owned(),
            _ => format!("{} ({}, {})", job.title, job.org_unit, job.location),
        };
        out.push_str("    <item>\n");
        out.push_str(&format!(
            "      <title>{}</title>\n",
            xml_escape_text(&job.title)
        ));
        out.push_str(&format!(
            "      <link>{}</link>\n",
            xml_escape_text(&apply_url)
        ));
        out.push_str(&format!(
            "      <guid isPermaLink=\"false\">{}</guid>\n",
            job.id
        ));
        out.push_str(&format!(
            "      <pubDate>{}</pubDate>\n",
            rfc822(job.created_at)
        ));
        out.push_str(&format!(
            "      <description>{}</description>\n",
            xml_escape_text(&description)
        ));
        if !job.employment_type.trim().is_empty() {
            out.push_str(&format!(
                "      <category>{}</category>\n",
                xml_escape_text(&job.employment_type)
            ));
        }
        out.push_str("    </item>\n");
    }
    out.push_str("  </channel>\n</rss>\n");
    Ok(out)
}

/// Map the free-text `employment_type` to the schema.org enum Google
/// for Jobs expects. Unknown values become `OTHER` (valid, if less
/// specific) rather than being dropped or guessed further.
fn google_employment_type(raw: &str) -> &'static str {
    let normalized: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == '-' || c == ' ' { '_' } else { c })
        .collect();
    match normalized.trim_matches('_') {
        "full_time" | "fulltime" | "permanent" | "tetap" => "FULL_TIME",
        "part_time" | "parttime" | "paruh_waktu" => "PART_TIME",
        "contract" | "kontrak" | "fixed_term" | "freelance" => "CONTRACT",
        "temporary" | "temp" | "sementara" => "TEMPORARY",
        "intern" | "internship" | "magang" => "INTERN",
        "volunteer" | "sukarelawan" | "relawan" => "VOLUNTEER",
        _ => "OTHER",
    }
}

#[derive(Serialize)]
struct JobPostingLd {
    #[serde(rename = "@context")]
    context: &'static str,
    #[serde(rename = "@type")]
    posting_type: &'static str,
    #[serde(rename = "@id")]
    id: String,
    title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    description: String,
    url: String,
    #[serde(rename = "datePosted")]
    date_posted: String,
    #[serde(rename = "validThrough", skip_serializing_if = "Option::is_none")]
    valid_through: Option<String>,
    #[serde(rename = "employmentType")]
    employment_type: String,
    #[serde(rename = "hiringOrganization")]
    hiring_organization: LdOrganization,
    #[serde(rename = "jobLocation", skip_serializing_if = "Option::is_none")]
    job_location: Option<LdPlace>,
    identifier: LdIdentifier,
    #[serde(rename = "directApply")]
    direct_apply: bool,
}

#[derive(Serialize)]
struct LdOrganization {
    #[serde(rename = "@type")]
    organization_type: &'static str,
    name: String,
}

#[derive(Serialize)]
struct LdPlace {
    #[serde(rename = "@type")]
    place_type: &'static str,
    address: LdPostalAddress,
}

#[derive(Serialize)]
struct LdPostalAddress {
    #[serde(rename = "@type")]
    address_type: &'static str,
    #[serde(rename = "addressLocality")]
    address_locality: String,
}

#[derive(Serialize)]
struct LdIdentifier {
    #[serde(rename = "@type")]
    identifier_type: &'static str,
    name: &'static str,
    value: String,
}

fn build_job_posting_ld(
    job: &Job,
    company: &str,
    base: &str,
    config: &JobBoardConfig,
) -> DomainResult<JobPostingLd> {
    let apply_url = build_apply_url(job.id, &config.source_tag, base)?;
    let description = match job.description.as_deref() {
        Some(text) if !text.trim().is_empty() => text.to_owned(),
        _ => String::new(),
    };
    // Job.location is free text; the whole string becomes the locality.
    // Operators should keep it city-shaped for Google validity. No
    // country is invented from it.
    let job_location = (!job.location.trim().is_empty()).then(|| LdPlace {
        place_type: "Place",
        address: LdPostalAddress {
            address_type: "PostalAddress",
            address_locality: job.location.clone(),
        },
    });
    Ok(JobPostingLd {
        context: "https://schema.org",
        posting_type: "JobPosting",
        id: apply_url.clone(),
        title: job.title.clone(),
        description,
        url: apply_url,
        date_posted: date_only(job.created_at),
        valid_through: config.expiry_for(job.id).map(|expiry| expiry.to_string()),
        employment_type: google_employment_type(&job.employment_type).to_owned(),
        hiring_organization: LdOrganization {
            organization_type: "Organization",
            name: company.to_owned(),
        },
        job_location,
        identifier: LdIdentifier {
            identifier_type: "PropertyValue",
            name: "HRAgents Job ID",
            value: job.id.to_string(),
        },
        direct_apply: true,
    })
}

fn serialize_json_ld<T: Serialize>(value: &T) -> DomainResult<String> {
    let mut rendered = serde_json::to_string_pretty(value).map_err(|err| {
        DomainError::invariant(format!("job posting JSON-LD failed to serialize: {err}"))
    })?;
    rendered.push('\n');
    Ok(rendered)
}

/// Google-for-Jobs JSON-LD (`schema.org/JobPosting`) for one job,
/// ready to embed in that job's career page. Errors unless the job
/// is currently syndicatable (Open and unexpired). `description` and
/// `jobLocation` are omitted when the job carries no such data.
pub fn job_posting_json_ld(
    job: &Job,
    company: &str,
    config: &JobBoardConfig,
) -> DomainResult<String> {
    config.validate()?;
    let company = validate_company_name(company)?;
    let base = normalize_apply_base_url(&config.apply_base_url)?;
    ensure_syndicatable(job, config)?;
    serialize_json_ld(&build_job_posting_ld(job, &company, &base, config)?)
}

/// JSON-LD for a listing page: a JSON array of `JobPosting` objects
/// for every eligible job, sorted by job id. Empty input (or no
/// eligible jobs) yields the valid empty array `[]`.
pub fn job_postings_json_ld(
    jobs: &[Job],
    company: &str,
    config: &JobBoardConfig,
) -> DomainResult<String> {
    let (company, base, eligible) = prepare_feed_inputs(jobs, company, config)?;
    let mut postings = Vec::with_capacity(eligible.len());
    for job in &eligible {
        postings.push(build_job_posting_ld(job, &company, &base, config)?);
    }
    serialize_json_ld(&postings)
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

    // ── Job-board syndication feeds (negative cases first) ──

    const FEED_JOB_A: &str = "00000000-0000-4000-8000-00000000000a";
    const FEED_JOB_B: &str = "00000000-0000-4000-8000-00000000000b";
    const FEED_JOB_C: &str = "00000000-0000-4000-8000-00000000000c";
    const FEED_JOB_D: &str = "00000000-0000-4000-8000-00000000000d";

    fn feed_job_id(id: &str) -> JobId {
        JobId::from_uuid(uuid::Uuid::parse_str(id).unwrap())
    }

    fn feed_job(id: &str, title: &str, status: JobStatus) -> Job {
        Job {
            id: feed_job_id(id),
            title: title.to_owned(),
            org_unit: "Engineering".to_owned(),
            location: "Jakarta".to_owned(),
            employment_type: "full_time".to_owned(),
            status,
            openings: 1,
            rubric_id: None,
            created_at: UtcInstant::from_rfc3339("2026-12-01T01:00:00Z").unwrap(),
            description: Some("Build payroll services.".to_owned()),
            requisition_no: None,
            requested_by: None,
            justification: None,
            approved_by: None,
            approved_at: None,
            posting_channels: vec!["web_karir_test".to_owned()],
            fad_required_majors: Vec::new(),
            fad_min_gpa_centi: None,
            fad_min_experience_months: None,
            fad_min_accreditation: None,
            expires_on: None,
        }
    }

    fn feed_config() -> JobBoardConfig {
        JobBoardConfig::new(
            "https://careers.example.com/",
            "indeed-xml",
            UtcInstant::from_rfc3339("2026-12-16T02:00:00Z").unwrap(),
        )
    }

    #[test]
    fn syndication_draft_job_never_appears() {
        let jobs = vec![
            feed_job(FEED_JOB_A, "Open Role", JobStatus::Open),
            feed_job(FEED_JOB_B, "Draft Role", JobStatus::Draft),
        ];
        let config = feed_config();
        for feed in [
            indeed_xml_feed(&jobs, "Acme", &config).unwrap(),
            job_board_json_feed(&jobs, "Acme", &config).unwrap(),
            rss_feed(&jobs, "Acme", &config).unwrap(),
            job_postings_json_ld(&jobs, "Acme", &config).unwrap(),
        ] {
            assert!(feed.contains("Open Role"));
            assert!(!feed.contains("Draft Role"), "draft leaked: {feed}");
        }
        assert!(job_posting_json_ld(&jobs[1], "Acme", &config).is_err());
    }

    #[test]
    fn syndication_closed_and_paused_jobs_never_appear() {
        let jobs = vec![
            feed_job(FEED_JOB_A, "Closed Role", JobStatus::Closed),
            feed_job(FEED_JOB_B, "Paused Role", JobStatus::Paused),
        ];
        let config = feed_config();
        let xml = indeed_xml_feed(&jobs, "Acme", &config).unwrap();
        assert!(!xml.contains("<job>"));
        assert!(!xml.contains("Closed Role"));
        assert!(!xml.contains("Paused Role"));
        let err = job_posting_json_ld(&jobs[0], "Acme", &config).unwrap_err();
        assert_eq!(err.code(), "E_BOARD_JOB_NOT_OPEN");
    }

    #[test]
    fn syndication_expired_open_job_excluded_expiry_day_included() {
        let config = feed_config()
            .with_job_expiry(
                feed_job_id(FEED_JOB_A),
                BusinessDate::parse("2026-12-15").unwrap(),
            )
            .with_job_expiry(
                feed_job_id(FEED_JOB_B),
                BusinessDate::parse("2026-12-16").unwrap(),
            )
            .with_job_expiry(
                feed_job_id(FEED_JOB_C),
                BusinessDate::parse("2026-12-31").unwrap(),
            );
        let jobs = vec![
            feed_job(FEED_JOB_A, "Expired Role", JobStatus::Open),
            feed_job(FEED_JOB_B, "Last Day Role", JobStatus::Open),
            feed_job(FEED_JOB_C, "Future Role", JobStatus::Open),
            feed_job(FEED_JOB_D, "No Expiry Role", JobStatus::Open),
        ];
        let xml = indeed_xml_feed(&jobs, "Acme", &config).unwrap();
        assert!(!xml.contains("Expired Role"));
        assert!(xml.contains("<expire_date>2026-12-16</expire_date>"));
        assert!(xml.contains("<expire_date>2026-12-31</expire_date>"));
        assert_eq!(xml.matches("<job>").count(), 3);

        let json = job_board_json_feed(&jobs, "Acme", &config).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["count"], 3);
        let jobs_json = value["jobs"].as_array().unwrap();
        assert_eq!(jobs_json[0]["expires_on"], "2026-12-16");
        assert_eq!(jobs_json[1]["expires_on"], "2026-12-31");
        assert!(jobs_json[2]["expires_on"].is_null());

        let err = job_posting_json_ld(&jobs[0], "Acme", &config).unwrap_err();
        assert_eq!(err.code(), "E_BOARD_JOB_EXPIRED");
    }

    #[test]
    fn syndication_xml_escapes_specials_and_cdata_terminator() {
        let mut job = feed_job(FEED_JOB_A, "A & B <Lead> \"Core\" 'X'", JobStatus::Open);
        job.description = Some(
            "5 > 3 & 2 < 4 ]]> \"quoted\" 'apos' <script>alert(1)</script>\u{0001}tail".to_owned(),
        );
        let xml = indeed_xml_feed(&[job], "Acme & Co", &feed_config()).unwrap();
        assert!(
            xml.contains("<title>A &amp; B &lt;Lead&gt; &quot;Core&quot; &apos;X&apos;</title>"),
            "escaped title missing: {xml}"
        );
        assert!(xml.contains("<publisher>Acme &amp; Co</publisher>"));
        assert!(xml.contains("]]&gt;"));
        assert!(!xml.contains("]]>"), "raw CDATA terminator leaked: {xml}");
        assert!(!xml.contains("<script>"));
        assert!(!xml.contains("A & B"));
        assert!(!xml.contains('\u{0001}'), "control char leaked: {xml}");
        let rss = rss_feed(
            &[feed_job(FEED_JOB_A, "A & B", JobStatus::Open)],
            "Acme & Co",
            &feed_config(),
        )
        .unwrap();
        assert!(rss.contains("<title>A &amp; B</title>"));
        assert!(!rss.contains("A & B"));
    }

    #[test]
    fn syndication_json_feed_ordering_stable_regardless_of_input_order() {
        let a = feed_job(FEED_JOB_A, "Role A", JobStatus::Open);
        let b = feed_job(FEED_JOB_B, "Role B", JobStatus::Open);
        let c = feed_job(FEED_JOB_C, "Role C", JobStatus::Open);
        let config = feed_config();
        let forward =
            job_board_json_feed(&[a.clone(), b.clone(), c.clone()], "Acme", &config).unwrap();
        let reversed = job_board_json_feed(&[c, b, a], "Acme", &config).unwrap();
        assert_eq!(forward, reversed, "input order changed the bytes");
        let value: serde_json::Value = serde_json::from_str(&forward).unwrap();
        assert_eq!(value["format"], "hragents-job-boards/1");
        assert_eq!(value["count"], 3);
        let ids: Vec<&str> = value["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|job| job["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, [FEED_JOB_A, FEED_JOB_B, FEED_JOB_C]);
        let first = &value["jobs"][0];
        assert_eq!(first["org_unit"], "Engineering");
        assert_eq!(first["employment_type"], "full_time");
        assert_eq!(first["openings"], 1);
        assert_eq!(first["date_posted"], "2026-12-01T01:00:00.000Z");
        assert!(first["expires_on"].is_null());
        // Byte-identical on repeat calls with the same inputs.
        assert_eq!(
            forward,
            job_board_json_feed(
                &[
                    feed_job(FEED_JOB_A, "Role A", JobStatus::Open),
                    feed_job(FEED_JOB_B, "Role B", JobStatus::Open),
                    feed_job(FEED_JOB_C, "Role C", JobStatus::Open),
                ],
                "Acme",
                &config
            )
            .unwrap()
        );
    }

    #[test]
    fn syndication_apply_url_scheme_and_base_normalisation() {
        assert_eq!(
            build_apply_url(
                feed_job_id(FEED_JOB_A),
                "indeed-xml",
                "https://careers.example.com/"
            )
            .unwrap(),
            format!("https://careers.example.com/jobs/{FEED_JOB_A}?utm_source=indeed-xml")
        );
        assert_eq!(
            build_apply_url(
                feed_job_id(FEED_JOB_A),
                "indeed-xml",
                "https://example.com/careers/"
            )
            .unwrap(),
            format!("https://example.com/careers/jobs/{FEED_JOB_A}?utm_source=indeed-xml")
        );
        assert_eq!(
            build_apply_url(feed_job_id(FEED_JOB_A), "indeed-xml", "HTTPS://Example.COM").unwrap(),
            format!("https://Example.COM/jobs/{FEED_JOB_A}?utm_source=indeed-xml")
        );
        assert_eq!(
            normalize_apply_base_url("https://example.com/careers///").unwrap(),
            "https://example.com/careers"
        );
    }

    #[test]
    fn syndication_non_https_non_loopback_base_rejected() {
        let id = feed_job_id(FEED_JOB_A);
        for base in [
            "http://example.com",
            "http://192.168.0.1:8080",
            "http://127.0.0.1.evil.com",
            "ftp://example.com",
            "example.com",
            "https://",
            "https://example.com/careers?x=1",
            "https://example.com/careers#frag",
            "https://user@example.com",
            "https://exa mple.com",
            "",
        ] {
            let err = build_apply_url(id, "indeed-xml", base).unwrap_err();
            assert_eq!(err.code(), "E_BOARD_BASE_URL", "base accepted: {base}");
        }
        for base in [
            "https://example.com",
            "https://careers.example.com:443/careers",
            "http://localhost",
            "http://localhost:3000",
            "http://127.0.0.1:8080",
            "http://127.5.0.9",
            "http://[::1]:3000",
        ] {
            assert!(
                build_apply_url(id, "indeed-xml", base).is_ok(),
                "base rejected: {base}"
            );
        }
        let mut config = feed_config();
        config.apply_base_url = "http://example.com".to_owned();
        assert!(indeed_xml_feed(&[], "Acme", &config).is_err());
    }

    #[test]
    fn syndication_bad_source_tag_rejected() {
        let id = feed_job_id(FEED_JOB_A);
        for tag in [
            "", "Indeed", "bad tag", "bad_tag", "-lead", "trail-", "a--b", "tag!",
        ] {
            let err = build_apply_url(id, tag, "https://example.com").unwrap_err();
            assert_eq!(err.code(), "E_BOARD_SOURCE_TAG", "tag accepted: {tag:?}");
        }
        let too_long = "a".repeat(33);
        assert!(validate_board_source_tag(&too_long).is_err());
        let max_len = "a".repeat(32);
        assert!(validate_board_source_tag(&max_len).is_ok());
        for tag in ["indeed", "google-jobs", "a", "board2-xml"] {
            assert!(
                validate_board_source_tag(tag).is_ok(),
                "tag rejected: {tag}"
            );
        }
        let mut config = feed_config();
        config.source_tag = "Bad Tag".to_owned();
        assert!(rss_feed(&[], "Acme", &config).is_err());
    }

    #[test]
    fn syndication_empty_company_rejected() {
        let config = feed_config();
        assert!(indeed_xml_feed(&[], "  ", &config).is_err());
        assert!(job_board_json_feed(&[], "", &config).is_err());
        assert!(rss_feed(&[], "Acme\nEvil", &config).is_err());
    }

    #[test]
    fn syndication_empty_eligible_set_yields_valid_empty_feeds() {
        let jobs = vec![feed_job(FEED_JOB_A, "Draft Only", JobStatus::Draft)];
        let config = feed_config();

        let xml = indeed_xml_feed(&jobs, "Acme", &config).unwrap();
        assert!(xml.contains("<source>") && xml.contains("</source>"));
        assert!(!xml.contains("<job>"), "empty feed emitted a job: {xml}");
        assert!(xml.ends_with("</source>\n"));

        let json = job_board_json_feed(&jobs, "Acme", &config).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["format"], "hragents-job-boards/1");
        assert_eq!(value["count"], 0);
        assert_eq!(value["jobs"], serde_json::json!([]));

        let empty_slice_json = job_board_json_feed(&[], "Acme", &config).unwrap();
        assert_eq!(empty_slice_json, json);

        let rss = rss_feed(&jobs, "Acme", &config).unwrap();
        assert!(rss.contains("<channel>") && rss.contains("</channel>"));
        assert!(!rss.contains("<item>"), "empty RSS emitted an item: {rss}");

        assert_eq!(
            job_postings_json_ld(&jobs, "Acme", &config).unwrap().trim(),
            "[]"
        );
    }

    #[test]
    fn syndication_indeed_and_rss_carry_posted_dates_and_fields() {
        let jobs = vec![feed_job(FEED_JOB_A, "Backend Engineer", JobStatus::Open)];
        let config = feed_config();
        let xml = indeed_xml_feed(&jobs, "Acme", &config).unwrap();
        assert!(xml.contains("<publisher>Acme</publisher>"));
        assert!(xml.contains("<link>https://careers.example.com</link>"));
        assert!(xml.contains("<title>Backend Engineer</title>"));
        assert!(xml.contains("<company>Acme</company>"));
        assert!(xml.contains("<location>Jakarta</location>"));
        assert!(xml.contains("<job_type>full_time</job_type>"));
        assert!(xml.contains("<date_posted>2026-12-01</date_posted>"));
        assert!(!xml.contains("<expire_date>"));
        assert!(xml.contains(
            &format!("<apply_url>https://careers.example.com/jobs/{FEED_JOB_A}?utm_source=indeed-xml</apply_url>")
        ));

        let rss = rss_feed(&jobs, "Acme", &config).unwrap();
        assert!(rss.contains("<title>Acme Jobs</title>"));
        assert!(rss.contains("<pubDate>Tue, 01 Dec 2026 01:00:00 GMT</pubDate>"));
        assert!(rss.contains("<lastBuildDate>Wed, 16 Dec 2026 02:00:00 GMT</lastBuildDate>"));
        assert!(rss.contains(&format!("<guid isPermaLink=\"false\">{FEED_JOB_A}</guid>")));
    }

    #[test]
    fn syndication_json_ld_required_fields_present() {
        let mut job = feed_job(FEED_JOB_B, "Backend Engineer", JobStatus::Open);
        job.employment_type = "Kontrak".to_owned();
        let config = feed_config().with_job_expiry(
            feed_job_id(FEED_JOB_B),
            BusinessDate::parse("2026-12-31").unwrap(),
        );
        let ld = job_posting_json_ld(&job, "Acme", &config).unwrap();
        let value: serde_json::Value = serde_json::from_str(&ld).unwrap();
        assert_eq!(value["@context"], "https://schema.org");
        assert_eq!(value["@type"], "JobPosting");
        assert_eq!(value["title"], "Backend Engineer");
        assert_eq!(value["description"], "Build payroll services.");
        assert_eq!(value["datePosted"], "2026-12-01");
        assert_eq!(value["validThrough"], "2026-12-31");
        assert_eq!(value["employmentType"], "CONTRACT");
        assert_eq!(value["hiringOrganization"]["@type"], "Organization");
        assert_eq!(value["hiringOrganization"]["name"], "Acme");
        assert_eq!(value["jobLocation"]["@type"], "Place");
        assert_eq!(
            value["jobLocation"]["address"]["addressLocality"],
            "Jakarta"
        );
        assert_eq!(value["identifier"]["value"], FEED_JOB_B);
        assert_eq!(value["directApply"], true);
        assert!(
            value["url"]
                .as_str()
                .unwrap()
                .ends_with("?utm_source=indeed-xml")
        );

        // Employment-type mapping, incl. the safe OTHER fallback.
        assert_eq!(google_employment_type("Full-time"), "FULL_TIME");
        assert_eq!(google_employment_type("paruh waktu"), "PART_TIME");
        assert_eq!(google_employment_type("magang"), "INTERN");
        assert_eq!(google_employment_type(""), "OTHER");
        assert_eq!(google_employment_type("gig"), "OTHER");

        // No description / location / expiry on the job → fields omitted,
        // never invented.
        let mut bare = feed_job(FEED_JOB_C, "Bare Role", JobStatus::Open);
        bare.description = None;
        bare.location = String::new();
        let bare_ld = job_posting_json_ld(&bare, "Acme", &feed_config()).unwrap();
        let bare_value: serde_json::Value = serde_json::from_str(&bare_ld).unwrap();
        assert!(bare_value.get("description").is_none());
        assert!(bare_value.get("jobLocation").is_none());
        assert!(bare_value.get("validThrough").is_none());
    }
}
