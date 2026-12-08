//! AI-assisted interview: structured guides, transcript evidence, human
//! scorecards, deterministic aggregation.
//!
//! Hard rule, enforced by types: a language model may propose interview
//! questions, extract verbatim quotes from a transcript, and draft a
//! summary. It never rates a candidate. Ratings are entered by a named
//! human operator; aggregation here is pure arithmetic over those ratings.

use crate::error::{DomainError, DomainResult};
use crate::hiring::Rubric;
use crate::ids::{
    ApplicationId, DocumentId, InterviewScorecardId, InterviewSessionId, OperatorId, ScheduleId,
};
use crate::time::UtcInstant;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const INTERVIEW_RATING_MIN: u8 = 1;
pub const INTERVIEW_RATING_MAX: u8 = 5;
/// Range (max-min) at or above which a dimension is flagged `disagreement`.
pub const INTERVIEW_DISAGREEMENT_RANGE: u8 = 3;
/// Character cap for a stored transcript quote.
pub const MAX_TRANSCRIPT_QUOTE_CHARS: usize = 500;
/// Character cap for a whole interview transcript (notes/transcript text).
pub const MAX_TRANSCRIPT_CHARS: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InterviewStatus {
    Scheduled,
    InProgress,
    AwaitingRatings,
    Submitted,
    DebriefConfirmed,
}

impl InterviewStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::InProgress => "in_progress",
            Self::AwaitingRatings => "awaiting_ratings",
            Self::Submitted => "submitted",
            Self::DebriefConfirmed => "debrief_confirmed",
        }
    }
}

/// One interview question in a (possibly AI-drafted, human-confirmed) guide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct InterviewQuestion {
    pub key: String,
    pub dimension_key: String,
    pub question: String,
    /// Verbatim CV/evidence quote the question is based on, when any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basis_quote: Option<String>,
}

impl InterviewQuestion {
    pub fn validate(&self) -> DomainResult<()> {
        if self.key.trim().is_empty() {
            return Err(DomainError::validation(
                "E_INTERVIEW_QUESTION_KEY",
                "every interview question needs a key",
            ));
        }
        if self.dimension_key.trim().is_empty() {
            return Err(DomainError::validation(
                "E_INTERVIEW_QUESTION_DIMENSION",
                "every interview question needs a rubric dimension",
            ));
        }
        let chars = self.question.trim().chars().count();
        if !(5..=600).contains(&chars) {
            return Err(DomainError::validation(
                "E_INTERVIEW_QUESTION",
                "an interview question needs between 5 and 600 characters",
            ));
        }
        if let Some(quote) = &self.basis_quote
            && quote.trim().chars().count() < 10
        {
            return Err(DomainError::validation(
                "E_INTERVIEW_BASIS_QUOTE",
                "a question basis quote needs at least 10 characters",
            ));
        }
        Ok(())
    }
}

/// Verbatim transcript span cited as evidence. The quote must appear in the
/// transcript text verbatim (checked at save time); spans are recorded so the
/// citation can be re-located after the transcript is re-read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TranscriptEvidence {
    pub dimension_key: String,
    /// Paragraph/line index (0-based) within the transcript.
    pub span_index: usize,
    pub quote: String,
    /// True when extracted by a model (still human-reviewed before use);
    /// false when pasted/typed by the interviewer.
    #[serde(default)]
    pub ai_extracted: bool,
}

impl TranscriptEvidence {
    pub fn validate(&self) -> DomainResult<()> {
        if self.dimension_key.trim().is_empty() {
            return Err(DomainError::validation(
                "E_INTERVIEW_EVIDENCE_DIMENSION",
                "evidence needs a rubric dimension",
            ));
        }
        let chars = self.quote.trim().chars().count();
        if !(10..=MAX_TRANSCRIPT_QUOTE_CHARS).contains(&chars) {
            return Err(DomainError::validation(
                "E_INTERVIEW_EVIDENCE_QUOTE",
                "evidence quotes need between 10 and 500 characters, copied verbatim from the transcript",
            ));
        }
        Ok(())
    }
}

/// Does `quote` occur verbatim in `transcript`? Returns its span index when
/// found, where spans are split on blank lines (paragraphs), falling back to
/// per-line splitting when the text has no blank lines.
pub fn locate_transcript_quote(transcript: &str, quote: &str) -> Option<usize> {
    let needle = quote.trim();
    if needle.is_empty() {
        return None;
    }
    if transcript.contains(needle) {
        return Some(span_index_of(transcript, needle));
    }
    // Tolerate whitespace reformatting (e.g. line wraps) while still
    // requiring every word of the quote, in order, verbatim.
    let collapsed_transcript = collapse_whitespace(transcript);
    let collapsed_quote = collapse_whitespace(needle);
    if collapsed_transcript.contains(&collapsed_quote) {
        return Some(span_index_of(&collapsed_transcript, &collapsed_quote));
    }
    None
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn span_index_of(transcript: &str, needle: &str) -> usize {
    let paragraphs: Vec<&str> = transcript.split("\n\n").collect();
    let spans: Vec<&str> = if paragraphs.len() > 1 {
        paragraphs
    } else {
        transcript.lines().collect()
    };
    spans
        .iter()
        .position(|span| span.contains(needle))
        .unwrap_or(0)
}

/// One operator's ratings for one interview session. Only humans create
/// these; the submitting operator is taken from the session, never from a
/// request body (and never from a model).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScorecardRating {
    pub dimension_key: String,
    pub rating: u8,
    pub rationale: String,
    #[serde(default)]
    pub evidence: Vec<TranscriptEvidence>,
}

impl ScorecardRating {
    pub fn validate(&self) -> DomainResult<()> {
        if self.dimension_key.trim().is_empty() {
            return Err(DomainError::validation(
                "E_SCORECARD_DIMENSION",
                "every rating needs a rubric dimension",
            ));
        }
        if !(INTERVIEW_RATING_MIN..=INTERVIEW_RATING_MAX).contains(&self.rating) {
            return Err(DomainError::validation(
                "E_SCORECARD_RATING",
                "ratings are whole numbers from 1 to 5",
            ));
        }
        if self.rationale.trim().chars().count() < 10 {
            return Err(DomainError::validation(
                "E_SCORECARD_RATIONALE",
                "every rating needs a rationale of at least 10 characters",
            ));
        }
        for item in &self.evidence {
            item.validate()?;
            if item.dimension_key != self.dimension_key {
                return Err(DomainError::validation(
                    "E_SCORECARD_EVIDENCE_DIMENSION",
                    "evidence must cite the dimension it is attached to",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScorecardStatus {
    Draft,
    Submitted,
    Superseded,
}

impl ScorecardStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Submitted => "submitted",
            Self::Superseded => "superseded",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct InterviewScorecard {
    pub id: InterviewScorecardId,
    pub session_id: InterviewSessionId,
    pub operator_id: OperatorId,
    pub status: ScorecardStatus,
    pub ratings: Vec<ScorecardRating>,
    pub created_at: UtcInstant,
    pub submitted_at: Option<UtcInstant>,
}

impl InterviewScorecard {
    pub fn validate_against(&self, rubric: &Rubric) -> DomainResult<()> {
        let mut seen = std::collections::BTreeSet::new();
        for rating in &self.ratings {
            rating.validate()?;
            if !rubric
                .dimensions
                .iter()
                .any(|d| d.key == rating.dimension_key)
            {
                return Err(DomainError::validation(
                    "E_SCORECARD_DIMENSION_UNKNOWN",
                    format!(
                        "dimension {} is not in the frozen rubric",
                        rating.dimension_key
                    ),
                ));
            }
            if !seen.insert(rating.dimension_key.as_str()) {
                return Err(DomainError::validation(
                    "E_SCORECARD_DUPLICATE",
                    format!("dimension {} is rated twice", rating.dimension_key),
                ));
            }
        }
        Ok(())
    }
}

/// A scheduled interview with its frozen rubric snapshot, optional confirmed
/// schedule slot, transcript document, guide, extracted evidence and the
/// human-confirmed summary. AI output is always labelled (`*_ai`) and only
/// takes effect after a named human confirms it (`summary_final`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct InterviewSession {
    pub id: InterviewSessionId,
    pub application_id: ApplicationId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_proposal_id: Option<ScheduleId>,
    /// Frozen rubric snapshot taken at creation; later rubric edits do not
    /// rewrite this interview.
    pub rubric_json: String,
    pub status: InterviewStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_document_id: Option<DocumentId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_sha256: Option<String>,
    #[serde(default)]
    pub guide_json: String,
    #[serde(default)]
    pub evidence_json: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_ai: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_final: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_confirmed_by: Option<OperatorId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_confirmed_at: Option<UtcInstant>,
    pub created_by: OperatorId,
    pub created_at: UtcInstant,
}

impl InterviewSession {
    pub fn rubric(&self) -> DomainResult<Rubric> {
        let rubric: Rubric = serde_json::from_str(&self.rubric_json).map_err(|error| {
            DomainError::validation(
                "E_INTERVIEW_RUBRIC",
                format!("frozen rubric is unreadable: {error}"),
            )
        })?;
        rubric.validate()?;
        Ok(rubric)
    }

    pub fn guide(&self) -> DomainResult<Vec<InterviewQuestion>> {
        if self.guide_json.trim().is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_str(&self.guide_json).map_err(|error| {
            DomainError::validation("E_INTERVIEW_GUIDE", format!("guide is unreadable: {error}"))
        })
    }

    pub fn extracted_evidence(&self) -> DomainResult<Vec<TranscriptEvidence>> {
        if self.evidence_json.trim().is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_str(&self.evidence_json).map_err(|error| {
            DomainError::validation(
                "E_INTERVIEW_EVIDENCE",
                format!("evidence is unreadable: {error}"),
            )
        })
    }
}

/// Deterministic aggregation over submitted scorecards. Pure arithmetic:
/// per-dimension mean (half-even), rubric-weighted display average, and
/// flags. This average is an interview signal for the debrief; it never
/// feeds the CV evaluation merit floor or any automated decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct InterviewAggregate {
    pub session_id: InterviewSessionId,
    pub submitted_scorecards: usize,
    /// Per-dimension mean rating (1.00–5.00 ×100, half-even rounded).
    pub dimension_mean_centi: BTreeMap<String, i64>,
    /// Rubric-weighted mean across rated dimensions, ×100, half-even.
    /// Dimensions nobody rated are excluded and flagged.
    pub weighted_average_centi: Option<i64>,
    pub flags: Vec<String>,
    pub computed_at: UtcInstant,
}

pub fn aggregate_scorecards(
    session_id: InterviewSessionId,
    rubric: &Rubric,
    scorecards: &[InterviewScorecard],
    now: UtcInstant,
) -> DomainResult<InterviewAggregate> {
    let submitted: Vec<&InterviewScorecard> = scorecards
        .iter()
        .filter(|card| card.status == ScorecardStatus::Submitted)
        .collect();

    let mut dimension_mean_centi = BTreeMap::new();
    let mut flags = Vec::new();
    if submitted.is_empty() {
        flags.push("no_submitted_scorecards".to_owned());
    } else if submitted.len() == 1 {
        flags.push("single_rater".to_owned());
    }

    let mut weighted_sum = 0.0_f64;
    let mut weight_total = 0_i64;
    for dimension in &rubric.dimensions {
        let ratings: Vec<u8> = submitted
            .iter()
            .flat_map(|card| card.ratings.iter())
            .filter(|rating| rating.dimension_key == dimension.key)
            .map(|rating| rating.rating)
            .collect();
        if ratings.is_empty() {
            flags.push(format!("missing_dimension:{}", dimension.key));
            continue;
        }
        if ratings.iter().max().unwrap() - ratings.iter().min().unwrap()
            >= INTERVIEW_DISAGREEMENT_RANGE
        {
            flags.push(format!("disagreement:{}", dimension.key));
        }
        let has_evidence = submitted.iter().any(|card| {
            card.ratings
                .iter()
                .any(|rating| rating.dimension_key == dimension.key && !rating.evidence.is_empty())
        });
        if !has_evidence {
            flags.push(format!("missing_evidence:{}", dimension.key));
        }
        let mean_centi = round_half_even(
            ratings.iter().map(|rating| *rating as f64).sum::<f64>() / ratings.len() as f64 * 100.0,
        );
        dimension_mean_centi.insert(dimension.key.clone(), mean_centi);
        weighted_sum += (mean_centi as f64 / 100.0) * (dimension.weight_bp as f64 / 10_000.0);
        weight_total += dimension.weight_bp;
    }

    let weighted_average_centi = if weight_total > 0 {
        // Renormalise over rated dimensions only; missing ones are flagged.
        Some(round_half_even(
            weighted_sum / (weight_total as f64 / 10_000.0) * 100.0,
        ))
    } else {
        None
    };

    Ok(InterviewAggregate {
        session_id,
        submitted_scorecards: submitted.len(),
        dimension_mean_centi,
        weighted_average_centi,
        flags,
        computed_at: now,
    })
}

fn round_half_even(value: f64) -> i64 {
    // Mirrors hiring::round_half_even (kept local to avoid a new pub surface
    // on the frozen parity module).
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hiring::Dimension;

    fn test_rubric() -> Rubric {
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

    fn at() -> UtcInstant {
        UtcInstant::from_millis(1_760_000_000_000).unwrap()
    }

    fn card(status: ScorecardStatus, ratings: Vec<ScorecardRating>) -> InterviewScorecard {
        InterviewScorecard {
            id: InterviewScorecardId::new(),
            session_id: InterviewSessionId::new(),
            operator_id: OperatorId::new(),
            status,
            ratings,
            created_at: at(),
            submitted_at: None,
        }
    }

    fn rating(dimension: &str, value: u8) -> ScorecardRating {
        ScorecardRating {
            dimension_key: dimension.into(),
            rating: value,
            rationale: "observed concrete evidence in the answer".into(),
            evidence: vec![TranscriptEvidence {
                dimension_key: dimension.into(),
                span_index: 0,
                quote: "I shipped the migration with zero downtime".into(),
                ai_extracted: false,
            }],
        }
    }

    #[test]
    fn rating_range_and_rationale_are_enforced() {
        assert!(rating("skills", 0).validate().is_err());
        assert!(rating("skills", 6).validate().is_err());
        let mut thin = rating("skills", 3);
        thin.rationale = "ok".into();
        assert!(thin.validate().is_err());
        assert!(rating("skills", 1).validate().is_ok());
        assert!(rating("skills", 5).validate().is_ok());
    }

    #[test]
    fn aggregate_flags_disagreement_and_missing_evidence() {
        let rubric = test_rubric();
        let session = InterviewSessionId::new();
        let cards = vec![
            card(
                ScorecardStatus::Submitted,
                vec![rating("skills", 5), rating("impact", 4)],
            ),
            card(
                ScorecardStatus::Submitted,
                vec![
                    ScorecardRating {
                        dimension_key: "skills".into(),
                        rating: 2,
                        rationale: "could not explain the trade-offs asked about".into(),
                        evidence: vec![],
                    },
                    rating("impact", 4),
                ],
            ),
            // Drafts never count.
            card(
                ScorecardStatus::Draft,
                vec![rating("skills", 1), rating("impact", 1)],
            ),
        ];
        let aggregate = aggregate_scorecards(session, &rubric, &cards, at()).unwrap();
        assert_eq!(aggregate.submitted_scorecards, 2);
        assert_eq!(aggregate.dimension_mean_centi["skills"], 350);
        assert_eq!(aggregate.dimension_mean_centi["impact"], 400);
        assert!(aggregate.flags.iter().any(|f| f == "disagreement:skills"));
        assert!(
            !aggregate
                .flags
                .iter()
                .any(|f| f.starts_with("missing_evidence"))
        );
        // (5+2)/2=3.5 × 0.6 + 4.0 × 0.4 = 3.7 → 370
        assert_eq!(aggregate.weighted_average_centi, Some(370));
    }

    #[test]
    fn aggregate_with_no_submissions_is_flagged_not_zero() {
        let aggregate =
            aggregate_scorecards(InterviewSessionId::new(), &test_rubric(), &[], at()).unwrap();
        assert_eq!(aggregate.weighted_average_centi, None);
        assert!(
            aggregate
                .flags
                .contains(&"no_submitted_scorecards".to_owned())
        );
    }

    #[test]
    fn transcript_quote_must_exist_verbatim() {
        let transcript = "Candidate: I led the rebuild.\n\nInterviewer: Tell me about downtime.";
        assert_eq!(
            locate_transcript_quote(transcript, "I led the rebuild."),
            Some(0)
        );
        assert_eq!(
            locate_transcript_quote(transcript, "Tell me about downtime."),
            Some(1)
        );
        // Fabricated quote: absent from the transcript.
        assert_eq!(
            locate_transcript_quote(transcript, "I never miss a deadline, ever."),
            None
        );
        // Re-wrapped whitespace still locates.
        assert!(locate_transcript_quote("a  b\nc d e", "b c d").is_some());
    }

    #[test]
    fn scorecard_rejects_unknown_and_duplicate_dimensions() {
        let rubric = test_rubric();
        let mut unknown = card(ScorecardStatus::Draft, vec![rating("nope", 3)]);
        assert!(unknown.validate_against(&rubric).is_err());
        unknown.ratings = vec![rating("skills", 3), rating("skills", 4)];
        assert!(unknown.validate_against(&rubric).is_err());
    }
}
