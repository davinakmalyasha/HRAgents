//! Document replace: retire one document in favour of a corrected
//! upload without losing the audit trail.
//!
//! The old row and its encrypted blob are retained; the new row records
//! `replaces_document_id` and the old row records
//! `replaced_by_document_id`. Replaced documents drop out of the
//! active document lists/search (including the vault), while remaining
//! readable by id for audit and reachable through the explicit
//! include-replaced list/search variants in this module.
//!
//! Gating mirrors the document-delete lane exactly: only the
//! HrOperator/HrAdmin lane on an active session may replace, and the
//! reason is mandatory (same 5-character minimum as delete). The new
//! document takes its expiry, filename, mime type, and tags from the
//! caller's input — nothing is silently inherited from the old
//! document except owner identity, so a correction cannot quietly
//! carry a stale expiry or label forward. The new row starts
//! `Pending`, exactly like a fresh upload, and must be verified
//! through the normal path.

use super::{AppError, AppResult, AppService};
use hragents_core::Role;
use hragents_core::documents::{DocumentLineage, replacement_sha256_for, validate_replace_reason};
use hragents_core::error::DomainError;
use hragents_core::ids::{CandidateId, DocumentId};
use hragents_core::people::{Document, DocumentOwnerType, DocumentStatus};
use hragents_core::time::{BusinessDate, UtcInstant};
use hragents_store::document_crypto;
use serde::{Deserialize, Serialize};

/// Replacement upload supplied by the caller. `expires_on`, `filename`
/// (the title shown in the vault), `mime_type`, and `tags` are explicit
/// replacement metadata — they are never inherited from the old row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentReplaceInput {
    pub filename: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
    pub expires_on: Option<BusinessDate>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Lineage view for one document, returned by `document_lineage`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentLineageView {
    pub document_id: DocumentId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces_document_id: Option<DocumentId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by_document_id: Option<DocumentId>,
}

impl From<(DocumentId, DocumentLineage)> for DocumentLineageView {
    fn from((document_id, lineage): (DocumentId, DocumentLineage)) -> Self {
        Self {
            document_id,
            replaces_document_id: lineage.replaces_document_id,
            replaced_by_document_id: lineage.replaced_by_document_id,
        }
    }
}

impl AppService {
    /// Replace one document with corrected bytes.
    ///
    /// Refusals, all checked before the new blob is written: short
    /// reason, unknown document, already-replaced document,
    /// identical-sha256 bytes, an offer-letter reference
    /// (`offers.letter_document_id`, any status — the letter is the
    /// signed record once generated), and interview-transcript
    /// documents (transcripts are evidence; the delete lane refuses
    /// them outright and submitted scorecards lock them under the
    /// interview transcript rule, so replace refuses them outright
    /// too). The stored bytes of the old document must still pass the
    /// verified-bytes hash gate, so a tampered vault entry cannot be
    /// retired silently.
    ///
    /// Atomicity: the new blob is written durably first (encrypted on
    /// an encrypted install, exactly like `upload_document`), then a
    /// single transaction inserts the new row, records lineage on
    /// both rows, swaps any candidate document-list entry, and writes
    /// the `document.replaced` audit entry under the named operator.
    /// Any failure removes the new blob and leaves the old document
    /// untouched and active. The old blob is never deleted here.
    pub fn replace_document(
        &mut self,
        old_document_id: DocumentId,
        input: DocumentReplaceInput,
        reason: &str,
    ) -> AppResult<Document> {
        let now = UtcInstant::now();
        // Same lane as document delete: HrOperator/HrAdmin on an
        // active, mutable session; the reason is mandatory.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active_pub()?;
        let reason = validate_replace_reason(reason)?;

        let old = self.store().document(old_document_id)?;
        let lineage = self.store().document_lineage(old_document_id)?;
        if lineage.is_replaced() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_DOCUMENT_ALREADY_REPLACED",
                "this document has already been replaced; replacing it again is refused",
            )));
        }
        if self.store().document_is_offer_letter(old_document_id)? {
            return Err(AppError::Domain(DomainError::conflict(
                "E_DOCUMENT_IN_USE",
                "this document is the letter of an offer; offer letters are part of the signed record and cannot be replaced",
            )));
        }

        // Candidate updates and the transcript guard are resolved
        // before any blob is written, so a refusal never strands a file.
        let mut candidate_for_update: Option<hragents_core::hiring::Candidate> = None;
        if old.owner_type == DocumentOwnerType::Candidate {
            let candidate_id: CandidateId = old.owner_id.parse().map_err(|_| {
                AppError::Domain(DomainError::validation(
                    "E_OWNER",
                    "invalid candidate owner",
                ))
            })?;
            let candidate = self.store().candidate(candidate_id)?;
            for application in self.store().applications_for_candidate(candidate_id)? {
                for session in self.store().list_interview_sessions(application.id)? {
                    if session.transcript_document_id == Some(old_document_id) {
                        return Err(AppError::Domain(DomainError::conflict(
                            "E_DOCUMENT_IN_USE",
                            "this document is an interview transcript; transcripts are evidence and cannot be replaced (a submitted scorecard locks the transcript)",
                        )));
                    }
                }
            }
            if candidate.document_ids.contains(&old_document_id) {
                candidate_for_update = Some(candidate);
            }
        }

        if input.bytes.is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_EMPTY",
                "the selected file is empty",
            )));
        }
        if input.bytes.len() > 25 * 1024 * 1024 {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_TOO_LARGE",
                "documents are limited to 25 MB",
            )));
        }
        // Hash verification is never skipped: the old blob must match
        // its recorded upload hash, and identical replacement bytes
        // are refused as a no-op.
        let old_path = self.store().document_path(old_document_id)?;
        let _old_bytes = self.verified_document_bytes(&old, &old_path)?;
        let sha256 = replacement_sha256_for(&old.sha256, &input.bytes)?;

        let safe_name = std::path::Path::new(&input.filename)
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("document");
        let extension = std::path::Path::new(safe_name)
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .map(|ext| format!(".{}", ext.to_lowercase()))
            .unwrap_or_default();
        let id = DocumentId::new();
        let stored_name = format!("{id}{extension}");
        let path = self.documents_dir.join(&stored_name);
        // Same storage path as upload: sealed on an encrypted install,
        // durable staging write before the committing transaction.
        let on_disk = match &self.document_key {
            Some(key) => document_crypto::encrypt(key, &input.bytes)?,
            None => input.bytes.clone(),
        };
        hragents_store::security::write_blob_durably(&path, &on_disk).map_err(AppError::Export)?;

        let document = Document {
            id,
            owner_type: old.owner_type,
            owner_id: old.owner_id.clone(),
            filename: safe_name.to_owned(),
            mime_type: input.mime_type.clone(),
            sha256,
            size_bytes: input.bytes.len() as i64,
            status: DocumentStatus::Pending,
            expires_on: input.expires_on,
            uploaded_at: now,
            verified_at: None,
            verified_by: None,
            rejection_reason: None,
            tags: input.tags.clone(),
        };
        let actor = self.actor()?;
        let storage_path = path.display().to_string();
        let old_subject_id = old_document_id.to_string();
        let new_subject_id = document.id.to_string();
        let old_filename = old.filename.clone();
        let old_sha256 = old.sha256.clone();
        let owner_type_label = format!("{:?}", old.owner_type);
        let owner_id = old.owner_id.clone();
        let new_filename = document.filename.clone();
        let new_mime_type = input.mime_type.clone();
        let new_sha256 = document.sha256.clone();
        let new_size_bytes = document.size_bytes;
        let result = self.store_mut().transact(|tx| {
            tx.save_document(&document, &storage_path)?;
            tx.mark_document_replaced(old_document_id, document.id)?;
            if let Some(candidate) = &mut candidate_for_update {
                let position = candidate
                    .document_ids
                    .iter()
                    .position(|entry| *entry == old_document_id);
                if let Some(position) = position {
                    candidate.document_ids[position] = document.id;
                }
                tx.save_candidate(candidate)?;
            }
            tx.append_audit(
                &actor,
                "document.replaced",
                "document",
                &new_subject_id,
                serde_json::json!({
                    "old_document_id": old_subject_id,
                    "replaces_document_id": old_subject_id,
                    "old_filename": old_filename,
                    "old_sha256": old_sha256,
                    "filename": new_filename,
                    "mime_type": new_mime_type,
                    "size_bytes": new_size_bytes,
                    "sha256": new_sha256,
                    "reason": reason,
                    "owner_type": owner_type_label,
                    "owner_id": owner_id,
                }),
                now,
            )?;
            Ok(())
        });
        if let Err(error) = result {
            // Rollback (or pre-commit failure): the new blob must not
            // outlive its row, and the old document stays active.
            let _ = std::fs::remove_file(&path);
            return Err(error.into());
        }
        Ok(document)
    }

    /// Lineage for one document by id (replaced documents included).
    pub fn document_lineage(&self, document_id: DocumentId) -> AppResult<DocumentLineageView> {
        self.require_read()?;
        Ok(DocumentLineageView::from((
            document_id,
            self.store().document_lineage(document_id)?,
        )))
    }

    /// Owner document list including replaced (retired) documents.
    pub fn list_documents_including_replaced(
        &self,
        owner_type: DocumentOwnerType,
        owner_id: &str,
    ) -> AppResult<Vec<Document>> {
        self.require_read()?;
        Ok(self
            .store()
            .list_documents_filtered(owner_type, owner_id, true)?)
    }

    /// Vault search including replaced documents. Same filters and
    /// clamping as `search_documents_filtered`; the default vault
    /// search excludes replaced documents.
    pub fn search_documents_including_replaced(
        &self,
        query: &str,
        limit: usize,
        owner_type: Option<DocumentOwnerType>,
        status: Option<&str>,
        expires_before: Option<&str>,
    ) -> AppResult<Vec<Document>> {
        self.require_read()?;
        let limit = limit.clamp(1, 500);
        Ok(self
            .store()
            .search_all_documents_filtered_including_replaced(
                query.trim(),
                limit,
                owner_type,
                status,
                expires_before,
                true,
            )?)
    }
}
