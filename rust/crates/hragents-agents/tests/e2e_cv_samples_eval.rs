//! Aggregate-only evaluation over local real CV samples.
//!
//! The samples are real personal data and stay outside the repo
//! (gitignored). This harness never prints document text, names, or
//! contact values: per file it keeps only an anonymized index
//! (`S01..` by sorted filename), an outcome kind, character/byte
//! counts, and boolean email/phone/extractor hits. Output is one
//! aggregate summary table plus anonymized per-index lines.
//!
//! Run locally with:
//! `cargo test -p hragents-agents --test e2e_cv_samples_eval -- --ignored --nocapture`
//! Set `HRAGENTS_CVSAMPLES_DIR` (or legacy `HRAGENTS_CV_SAMPLES_DIR`) to
//! override the sample directory.
//! Without samples the test passes trivially, so CI never depends on them.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use hragents_agents::documents_text::extract_text;
use hragents_agents::{AgentError, ExtractionRequest, Extractor, KeywordExtractor};
use hragents_core::hiring::{Dimension, parse_cv_profile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ok,
    Empty,
    Unreadable,
    UnreadableEncrypted,
    Unsupported,
    Panic,
    IoError,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Ok => "ok",
            Kind::Empty => "empty",
            Kind::Unreadable => "unreadable",
            Kind::UnreadableEncrypted => "unreadable-encrypted",
            Kind::Unsupported => "unsupported",
            Kind::Panic => "panic",
            Kind::IoError => "io-error",
        }
    }
}

struct Row {
    index: usize,
    kind: Kind,
    chars: usize,
    bytes: usize,
    email: bool,
    phone: bool,
    phone_candidate: bool,
    extractor_ok: bool,
    extractor_any_score: bool,
}

/// Diagnostic only: does the extracted text contain a phone-like digit
/// run (9+ digits joined by common separators)? Distinguishes "no number
/// in the text" from "number present but the core ID-form parser passed".
/// Boolean out — the digits themselves never leave this function.
fn generic_phone_candidate(text: &str) -> bool {
    for line in text.lines() {
        let mut digits = 0usize;
        for c in line.chars() {
            if c.is_ascii_digit() {
                digits += 1;
                if digits >= 9 {
                    return true;
                }
            } else if !matches!(c, ' ' | '-' | '.' | '(' | ')' | '+') {
                digits = 0;
            }
        }
    }
    false
}

fn sample_dir() -> Option<PathBuf> {
    for var in ["HRAGENTS_CVSAMPLES_DIR", "HRAGENTS_CV_SAMPLES_DIR"] {
        if let Ok(dir) = std::env::var(var) {
            let dir = PathBuf::from(dir);
            if dir.is_dir() {
                return Some(dir);
            }
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let candidates = [
        manifest.join("../../../cvsamples/cvsamples"),
        manifest.join("../../cvsamples/cvsamples"),
        PathBuf::from("cvsamples/cvsamples"),
    ];
    candidates.into_iter().find(|dir| dir.is_dir())
}

fn rubric() -> Vec<Dimension> {
    ["skills", "experience", "education"]
        .into_iter()
        .map(|key| Dimension {
            key: key.into(),
            label: key.into(),
            weight_bp: 3_333,
        })
        .collect()
}

fn median(mut values: Vec<usize>) -> Option<usize> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        Some(values[mid])
    } else {
        Some((values[mid - 1] + values[mid]) / 2)
    }
}

#[test]
#[ignore = "needs local real CV samples (gitignored); run explicitly"]
fn cv_samples_aggregate_eval() {
    let Some(dir) = sample_dir() else {
        eprintln!("SKIPPED: no CV samples directory found (set HRAGENTS_CVSAMPLES_DIR)");
        return;
    };
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("pdf"))
            })
            .collect(),
        Err(_) => {
            eprintln!("SKIPPED: cannot list samples directory");
            return;
        }
    };
    if paths.is_empty() {
        eprintln!("SKIPPED: samples directory has no PDFs");
        return;
    }
    // Anonymized indices follow filename order; names are never printed.
    paths.sort_by(|a, b| {
        a.file_name()
            .unwrap_or_default()
            .cmp(b.file_name().unwrap_or_default())
    });

    let dimensions = rubric();
    let extractor = KeywordExtractor::new();
    let mut rows: Vec<Row> = Vec::new();
    let mut hyphen_line_ends: usize = 0;
    let mut hyphen_docs: usize = 0;
    let mut whitespace_tokens: usize = 0;
    let mut hashes: HashSet<String> = HashSet::new();

    // Silence panic messages during evaluation: a panicking parser must
    // be classified, not leak (or abort) — and library panics could echo
    // document-derived strings. The hook is restored before assertions.
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));

    for (position, path) in paths.iter().enumerate() {
        let index = position + 1;
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(_) => {
                rows.push(Row {
                    index,
                    kind: Kind::IoError,
                    chars: 0,
                    bytes: 0,
                    email: false,
                    phone: false,
                    phone_candidate: false,
                    extractor_ok: false,
                    extractor_any_score: false,
                });
                continue;
            }
        };
        let byte_len = bytes.len();
        // Hash only for distinct/duplicate counting; never printed.
        hashes.insert(hragents_core::audit::hex_sha256(&bytes));
        // Generic filename: only the extension routes the parser. The real
        // filename (often a person's name) never enters any message path.
        let outcome = catch_unwind(AssertUnwindSafe(|| extract_text("cv.pdf", &bytes)));
        let row = match outcome {
            Err(_) => Row {
                index,
                kind: Kind::Panic,
                chars: 0,
                bytes: byte_len,
                email: false,
                phone: false,
                phone_candidate: false,
                extractor_ok: false,
                extractor_any_score: false,
            },
            Ok(Err(AgentError::EmptyDocument)) => Row {
                index,
                kind: Kind::Empty,
                chars: 0,
                bytes: byte_len,
                email: false,
                phone: false,
                phone_candidate: false,
                extractor_ok: false,
                extractor_any_score: false,
            },
            Ok(Err(AgentError::Unreadable(message))) => {
                // Bucket by error class only; the message is never printed.
                let lower = message.to_lowercase();
                let kind = if lower.contains("encrypt") || lower.contains("password") {
                    Kind::UnreadableEncrypted
                } else {
                    Kind::Unreadable
                };
                Row {
                    index,
                    kind,
                    chars: 0,
                    bytes: byte_len,
                    email: false,
                    phone: false,
                    phone_candidate: false,
                    extractor_ok: false,
                    extractor_any_score: false,
                }
            }
            Ok(Err(AgentError::UnsupportedType(_))) => Row {
                index,
                kind: Kind::Unsupported,
                chars: 0,
                bytes: byte_len,
                email: false,
                phone: false,
                phone_candidate: false,
                extractor_ok: false,
                extractor_any_score: false,
            },
            Ok(Err(_)) => Row {
                index,
                kind: Kind::Unreadable,
                chars: 0,
                bytes: byte_len,
                email: false,
                phone: false,
                phone_candidate: false,
                extractor_ok: false,
                extractor_any_score: false,
            },
            Ok(Ok(text)) => {
                let this_hyphen = text
                    .lines()
                    .filter(|line| line.trim_end().ends_with('-'))
                    .count();
                hyphen_line_ends += this_hyphen;
                if this_hyphen > 0 {
                    hyphen_docs += 1;
                }
                whitespace_tokens += text.split_whitespace().count();
                // Core hiring tokenizers decide email/phone presence; only
                // the booleans survive — the profile itself is dropped.
                let profile = parse_cv_profile(&text);
                let (email, phone) = (profile.email.is_some(), profile.phone.is_some());
                drop(profile);
                let phone_candidate = generic_phone_candidate(&text);
                let extracted = catch_unwind(AssertUnwindSafe(|| {
                    extractor.extract(&ExtractionRequest {
                        document_text: text.clone(),
                        document_id: None,
                        dimensions: dimensions.clone(),
                    })
                }));
                let (extractor_ok, extractor_any_score) = match extracted {
                    Ok(Ok(result)) => {
                        let any = result
                            .runs
                            .first()
                            .is_some_and(|run| run.dimension_scores.values().any(|v| *v > 0));
                        (true, any)
                    }
                    _ => (false, false),
                };
                Row {
                    index,
                    kind: Kind::Ok,
                    chars: text.chars().count(),
                    bytes: byte_len,
                    email,
                    phone,
                    phone_candidate,
                    extractor_ok,
                    extractor_any_score,
                }
            }
        };
        rows.push(row);
    }

    std::panic::set_hook(previous_hook);

    let count = |kind: Kind| rows.iter().filter(|row| row.kind == kind).count();
    let ok_rows: Vec<&Row> = rows.iter().filter(|row| row.kind == Kind::Ok).collect();
    let char_counts: Vec<usize> = ok_rows.iter().map(|row| row.chars).collect();
    let total_chars: usize = char_counts.iter().sum();

    eprintln!("=== CV samples aggregate eval ===");
    eprintln!("total_pdfs: {}", rows.len());
    eprintln!("extracted_ok: {}", count(Kind::Ok));
    eprintln!("empty: {}", count(Kind::Empty));
    eprintln!("unreadable: {}", count(Kind::Unreadable));
    eprintln!("unreadable_encrypted: {}", count(Kind::UnreadableEncrypted));
    eprintln!("unsupported: {}", count(Kind::Unsupported));
    eprintln!("panic: {}", count(Kind::Panic));
    eprintln!("io_error: {}", count(Kind::IoError));
    eprintln!(
        "email_found: {}",
        ok_rows.iter().filter(|row| row.email).count()
    );
    eprintln!(
        "phone_found: {}",
        ok_rows.iter().filter(|row| row.phone).count()
    );
    eprintln!(
        "extractor_ok: {}",
        ok_rows.iter().filter(|row| row.extractor_ok).count()
    );
    eprintln!(
        "phone_candidate_found: {}",
        ok_rows.iter().filter(|row| row.phone_candidate).count()
    );
    eprintln!(
        "extractor_any_score: {}",
        ok_rows.iter().filter(|row| row.extractor_any_score).count()
    );
    eprintln!(
        "phone_candidate_not_core: {}",
        ok_rows
            .iter()
            .filter(|row| row.phone_candidate && !row.phone)
            .count()
    );
    eprintln!(
        "phone_core_not_candidate: {}",
        ok_rows
            .iter()
            .filter(|row| row.phone && !row.phone_candidate)
            .count()
    );
    eprintln!("distinct_sha256: {}", hashes.len());
    eprintln!(
        "duplicate_bytes: {}",
        rows.len().saturating_sub(hashes.len())
    );
    eprintln!("empty_likely_scanned_residual: {}", count(Kind::Empty));
    let byte_counts: Vec<usize> = ok_rows.iter().map(|row| row.bytes).collect();
    eprintln!("median_bytes_ok: {}", median(byte_counts).unwrap_or(0));
    eprintln!(
        "median_chars_ok: {}",
        median(char_counts.clone()).unwrap_or(0)
    );
    eprintln!(
        "min_chars_ok: {}",
        char_counts.iter().min().copied().unwrap_or(0)
    );
    eprintln!(
        "max_chars_ok: {}",
        char_counts.iter().max().copied().unwrap_or(0)
    );
    eprintln!(
        "hyphen_line_ends_ok_docs: {hyphen_line_ends} over {} ok docs (hyphen_docs={hyphen_docs})",
        ok_rows.len()
    );
    eprintln!(
        "chars_per_token_ok_docs: {}",
        total_chars.checked_div(whitespace_tokens).unwrap_or(0)
    );
    eprintln!("per-index (anonymized, class only):");
    for row in &rows {
        eprintln!("S{:02} kind={}", row.index, row.kind.label());
    }

    // The harness exists to measure; only a total loss is a hard failure.
    assert!(rows.len() > 1, "expected the local sample set");
    assert!(
        count(Kind::Ok) > 0,
        "no sample extracted any text — see aggregate table above"
    );
}

/// Synthetic edge cases (committed, no samples needed): coded errors,
/// never panics.
#[test]
fn corrupt_pdf_bytes_are_coded_error_not_panic() {
    let header_only = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\n%%EOF";
    assert!(matches!(
        extract_text("cv.pdf", header_only),
        Err(AgentError::Unreadable(_))
    ));
    assert!(matches!(
        extract_text("cv.pdf", b"not a pdf at all"),
        Err(AgentError::Unreadable(_))
    ));
}

#[test]
fn empty_and_oversize_are_coded_errors() {
    assert!(matches!(
        extract_text("cv.pdf", b""),
        Err(AgentError::EmptyDocument)
    ));
    let oversize = vec![b'a'; 25 * 1024 * 1024 + 1];
    assert!(matches!(
        extract_text("cv.txt", &oversize),
        Err(AgentError::Unreadable(_))
    ));
}
