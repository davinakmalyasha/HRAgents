//! Chunked, resumable CV batch intake.
//!
//! Files are staged as encrypted chunks under the data directory. Nothing is
//! parsed or written to the document vault until `commit_import_batch`, and a
//! failed file never aborts the rest of the batch. The raw CV bytes are never
//! left in a plaintext staging file when the installation is encrypted.

use super::{
    AppError, AppResult, AppService, BatchFileMeta, BatchItemOutcome, BatchOutcome,
    BatchScoreOutcome, BatchStageProgress, ImportBatchItemView, ImportBatchView,
};
use hragents_agents::{ExtractionRequest, Extractor, KeywordExtractor, documents_text};
use hragents_core::Role;
use hragents_core::audit::AuditActor;
use hragents_core::compliance::{ConsentPurpose, ConsentRecord, SubjectType};
use hragents_core::error::DomainError;
use hragents_core::hiring::{Application, ApplicationStage, Candidate, ConsentStatus, Evaluation};
use hragents_core::ids::{DocumentId, JobId};
use hragents_core::people::{Document, DocumentOwnerType, DocumentStatus};
use hragents_core::time::UtcInstant;
use hragents_store::document_crypto;
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: i64 = 25 * 1024 * 1024;
const MAX_TOTAL_BYTES: i64 = 1_000_000_000;
const MAX_FILES: usize = 100;
const MAX_CHUNK_BYTES: usize = 25 * 1024 * 1024;

impl AppService {
    /// Create a resumable batch and one item per file. Only metadata is sent;
    /// bytes arrive one chunk at a time through `stage_import_batch_chunk`.
    pub fn begin_import_batch(
        &mut self,
        job_id: JobId,
        files: Vec<BatchFileMeta>,
    ) -> AppResult<String> {
        let now = UtcInstant::now();
        self.require_active()?;
        let job = self.store.job(job_id)?;
        if job.status == hragents_core::hiring::JobStatus::Closed {
            return Err(AppError::Domain(DomainError::conflict(
                "E_JOB_CLOSED",
                "that job is closed; reopen it or choose another job",
            )));
        }
        if files.is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_EMPTY",
                "a batch needs at least one file",
            )));
        }
        if files.len() > MAX_FILES {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_TOO_LARGE",
                "a batch is capped at 100 files",
            )));
        }
        let mut total = 0_i64;
        for file in &files {
            if file.filename.trim().is_empty() {
                return Err(AppError::Domain(DomainError::validation(
                    "E_DOCUMENT_NAME",
                    "every batch file needs a filename",
                )));
            }
            if file.size_bytes < 0 || file.size_bytes > MAX_FILE_BYTES {
                return Err(AppError::Domain(DomainError::validation(
                    "E_DOCUMENT_SIZE",
                    format!("{} must be at most 25 MB", file.filename),
                )));
            }
            let lower = file.filename.to_lowercase();
            if !(lower.ends_with(".pdf") || lower.ends_with(".docx") || lower.ends_with(".txt")) {
                return Err(AppError::Domain(DomainError::validation(
                    "E_DOCUMENT_TYPE",
                    format!("{} must be a PDF, DOCX, or TXT file", file.filename),
                )));
            }
            total = total.checked_add(file.size_bytes).ok_or_else(|| {
                AppError::Domain(DomainError::validation(
                    "E_BATCH_TOO_LARGE",
                    "batch size overflowed",
                ))
            })?;
            if total > MAX_TOTAL_BYTES {
                return Err(AppError::Domain(DomainError::validation(
                    "E_BATCH_TOO_LARGE",
                    "a batch is capped at 1 GB",
                )));
            }
        }
        let operator = self.require_active()?.operator_name.clone();
        let actor = self.actor()?;
        let batch_id = format!("IB-{}", uuid::Uuid::new_v4().simple());
        let batch_dir = self.import_staging_dir(&batch_id)?;
        hragents_store::security::protect_dir(&batch_dir).map_err(AppError::Export)?;
        let total_files = files.len();
        let job_ref = job_id.to_string();
        let staged: Vec<(usize, String, String)> = files
            .iter()
            .enumerate()
            .map(|(position, file)| {
                (
                    position,
                    file.filename.clone(),
                    batch_dir
                        .join(format!("{position:04}"))
                        .display()
                        .to_string(),
                )
            })
            .collect();
        // Batch row, item rows, and the audit receipt commit together: a
        // failure part-way cannot leave a half-created committable batch.
        let created = self.store.transact(|tx| {
            tx.create_import_batch(
                &batch_id,
                "cv",
                &job_ref,
                &operator,
                total_files as i64,
                total,
                now,
            )?;
            for (position, filename, staged_path) in &staged {
                tx.add_staged_import_batch_item(
                    &batch_id,
                    filename,
                    staged_path,
                    *position as i64,
                    now,
                )?;
            }
            tx.append_audit(
                &actor,
                "candidates.batch_started",
                "import_batch",
                &batch_id,
                serde_json::json!({
                    "job_id": job_ref,
                    "files": total_files,
                    "bytes": total,
                }),
                now,
            )?;
            Ok(())
        });
        if let Err(error) = created {
            let _ = self.remove_staging_tree(&batch_id);
            return Err(error.into());
        }
        Ok(batch_id)
    }

    /// Stage one base64 chunk. The UI sends 1 MB chunks; the size cap also
    /// accepts a legacy one-shot payload up to 25 MB.
    pub fn stage_import_batch_chunk(
        &mut self,
        batch_id: &str,
        position: i64,
        offset: i64,
        chunk_base64: &str,
        last: bool,
    ) -> AppResult<BatchStageProgress> {
        use base64::Engine;
        // Session and size gates run before decoding: a locked app must not
        // allocate for a giant base64 argument it is going to refuse.
        self.require_active()?;
        if chunk_base64.len() > MAX_CHUNK_BYTES * 4 / 3 + 8 {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_SIZE",
                "a batch chunk must be between 1 byte and 25 MB",
            )));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(chunk_base64)
            .map_err(|_| {
                AppError::Domain(DomainError::validation(
                    "E_DOCUMENT_ENCODING",
                    "the batch chunk is not valid base64",
                ))
            })?;
        self.stage_import_bytes(batch_id, position, offset, &bytes, last)
    }

    pub(crate) fn stage_import_bytes(
        &mut self,
        batch_id: &str,
        position: i64,
        offset: i64,
        bytes: &[u8],
        last: bool,
    ) -> AppResult<BatchStageProgress> {
        let now = UtcInstant::now();
        self.require_active()?;
        if bytes.is_empty() || bytes.len() > MAX_CHUNK_BYTES {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_SIZE",
                "a batch chunk must be between 1 byte and 25 MB",
            )));
        }
        let status = self.store.import_batch_status(batch_id)?;
        if status != "staging" && status != "committing" {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_STATE",
                format!("batch {batch_id} is {status}, not accepting chunks"),
            )));
        }
        let item = self
            .store
            .list_import_batch_items(batch_id)?
            .into_iter()
            .find(|item| item.position == position)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "import_batch_item",
                    id: format!("{batch_id}:{position}"),
                })
            })?;
        if item.status == "imported" {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_STATE",
                format!("{} is already imported", item.filename),
            )));
        }
        if offset != item.bytes {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_OFFSET",
                format!(
                    "{}: next chunk offset is {}, got {offset}",
                    item.filename, item.bytes
                ),
            )));
        }
        let next_bytes = item.bytes + bytes.len() as i64;
        if next_bytes > MAX_FILE_BYTES {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_SIZE",
                format!("{} exceeds the 25 MB limit", item.filename),
            )));
        }
        // Derive the item directory from the trusted batch id and position,
        // not from the database's informational staged_path column.
        let item_dir = self
            .import_staging_dir(batch_id)?
            .join(format!("{position:04}"));
        hragents_store::security::protect_dir(&item_dir).map_err(AppError::Export)?;
        let chunk_path = item_dir.join(format!("{offset:012}.chunk"));
        let stored = match &self.document_key {
            Some(key) => document_crypto::encrypt(key, bytes)?,
            None => bytes.to_vec(),
        };
        // Sync BEFORE the staged-byte count advances: the database must
        // never claim bytes whose chunk file is not yet durable, or a
        // power loss turns a recoverable retry into permanent decrypt
        // failures at commit time.
        hragents_store::security::write_blob_durably(&chunk_path, &stored)
            .map_err(AppError::Export)?;
        if let Err(error) = hragents_store::security::protect_path(&chunk_path) {
            let _ = std::fs::remove_file(&chunk_path);
            return Err(AppError::Export(error));
        }
        if let Err(error) = self
            .store
            .update_import_batch_item_staged(batch_id, position, next_bytes, now)
        {
            let _ = std::fs::remove_file(&chunk_path);
            return Err(error.into());
        }
        Ok(BatchStageProgress {
            staged_bytes: next_bytes,
            complete: last,
        })
    }

    /// Commit every staged item, one transaction per file. Re-running is safe:
    /// already imported items are skipped and failed items are retried.
    pub fn commit_import_batch(&mut self, batch_id: &str) -> AppResult<BatchOutcome> {
        let now = UtcInstant::now();
        self.require_active()?;
        let status = self.store.import_batch_status(batch_id)?;
        if status == "cancelled" {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_STATE",
                "this batch was cancelled",
            )));
        }
        let source = self.store.import_batch_source(batch_id)?;
        let job_id: JobId = source.parse().map_err(|_| {
            AppError::Domain(DomainError::validation(
                "E_BATCH_JOB",
                "import batch has an invalid job reference",
            ))
        })?;
        self.store
            .set_import_batch_status(batch_id, "committing", now)?;
        let items = self.store.list_import_batch_items(batch_id)?;
        let actor = self.actor()?;
        let mut outcomes = Vec::with_capacity(items.len());
        for item in items {
            if item.status == "imported" {
                outcomes.push(outcome_from_item(&item));
                continue;
            }
            let result = self.read_staged_bytes(batch_id, &item).and_then(|bytes| {
                self.import_batch_file_bytes(
                    job_id,
                    &item.filename,
                    &bytes,
                    batch_id,
                    item.position,
                    &actor,
                    now,
                )
            });
            match result {
                Ok((candidate, application, document_id, _sha256)) => {
                    if let Ok(staging) = self.import_staging_dir(batch_id) {
                        let item_dir = staging.join(format!("{:04}", item.position));
                        if let Err(error) = std::fs::remove_dir_all(&item_dir) {
                            // The startup GC reaps terminal-batch staging,
                            // but log now so the leak is visible today.
                            hragents_core::logging::warn(
                                "batch-import",
                                &format!(
                                    "staging cleanup failed for {} (batch {batch_id}): {error}",
                                    item_dir.display()
                                ),
                            );
                        }
                    }
                    outcomes.push(BatchItemOutcome {
                        filename: item.filename,
                        status: "imported".into(),
                        candidate_id: Some(candidate.id.to_string()),
                        application_id: Some(application.id.to_string()),
                        document_id: Some(document_id.to_string()),
                        error_code: None,
                        error_detail: None,
                    });
                }
                Err(error) => {
                    let (status, code, detail) = classify_batch_error(&error);
                    if let Err(record_error) = self.store.update_import_batch_item_outcome(
                        batch_id,
                        item.position,
                        None,
                        &status,
                        code.as_deref(),
                        detail.as_deref(),
                        None,
                        None,
                        None,
                        now,
                    ) {
                        // The outcome row is the operator's only record
                        // of why this file failed; losing it silently
                        // would misreport the batch on re-list.
                        hragents_core::logging::warn(
                            "batch-import",
                            &format!(
                                "failed to record outcome for batch {batch_id} item {}: {record_error:?}",
                                item.position
                            ),
                        );
                    }
                    outcomes.push(BatchItemOutcome {
                        filename: item.filename,
                        status,
                        candidate_id: None,
                        application_id: None,
                        document_id: None,
                        error_code: code,
                        error_detail: detail,
                    });
                }
            }
        }
        let imported = outcomes
            .iter()
            .filter(|outcome| outcome.status == "imported")
            .count();
        let duplicates = outcomes
            .iter()
            .filter(|outcome| outcome.status == "duplicate")
            .count();
        let failed = outcomes.len() - imported - duplicates;
        let summary = serde_json::json!({
            "job_id": job_id.to_string(),
            "files": outcomes.len(),
            "imported": imported,
            "duplicates": duplicates,
            "failed": failed,
        });
        self.store.transact(|tx| {
            tx.complete_import_batch(batch_id, "completed", &summary, now)?;
            tx.append_audit(
                &actor,
                "candidates.batch_imported",
                "import_batch",
                batch_id,
                summary.clone(),
                now,
            )?;
            Ok(())
        })?;
        if let Err(error) = self.remove_staging_tree(batch_id) {
            // Encrypted staging trees must not linger invisibly: the
            // startup GC reaps terminal batches, and this log connects
            // a lingering tree to the batch that should have removed it.
            hragents_core::logging::warn(
                "batch-import",
                &format!("staging cleanup failed for batch {batch_id}: {error}"),
            );
        }
        Ok(BatchOutcome {
            batch_id: batch_id.to_owned(),
            imported,
            duplicates,
            failed,
            items: outcomes,
        })
    }

    pub fn list_import_batches(&self) -> AppResult<Vec<ImportBatchView>> {
        self.require_read()?;
        let mut batches = Vec::new();
        for batch in self.store.list_import_batches()? {
            let items = self
                .store
                .list_import_batch_items(&batch.id)?
                .into_iter()
                .map(item_view)
                .collect();
            batches.push(ImportBatchView {
                id: batch.id,
                source: batch.source,
                status: batch.status,
                total_files: batch.total_files,
                total_bytes: batch.total_bytes,
                created_at: batch.created_at,
                completed_at: batch.completed_at,
                items,
            });
        }
        Ok(batches)
    }

    pub fn cancel_import_batch(&mut self, batch_id: &str) -> AppResult<()> {
        let now = UtcInstant::now();
        self.require_active()?;
        // The batch must exist (and the id must be a well-formed single path
        // component) before anything is deleted: `batch_id` is renderer-
        // supplied, so `../../documents` must never reach `remove_dir_all`.
        let _ = self.import_staging_dir(batch_id)?;
        let _ = self.store.import_batch_status(batch_id)?;
        self.store
            .set_import_batch_status(batch_id, "cancelled", now)?;
        if let Err(error) = self.remove_staging_tree(batch_id) {
            // Encrypted staging trees must not linger invisibly: the
            // startup GC reaps terminal batches, and this log connects
            // a lingering tree to the batch that should have removed it.
            hragents_core::logging::warn(
                "batch-import",
                &format!("staging cleanup failed for batch {batch_id}: {error}"),
            );
        }
        let actor = self.actor()?;
        self.store.transact(|tx| {
            tx.append_audit(
                &actor,
                "candidates.batch_cancelled",
                "import_batch",
                batch_id,
                serde_json::json!({}),
                now,
            )?;
            Ok(())
        })?;
        Ok(())
    }

    fn import_staging_root(&self) -> PathBuf {
        let data_dir = self
            .documents_dir
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        data_dir.join("import-staging")
    }

    /// The staging directory for a batch. Batch ids are `IB-<32 hex>` —
    /// a single path component. Anything else (traversal sequences,
    /// absolute paths, separators) is refused before it can be joined.
    fn import_staging_dir(&self, batch_id: &str) -> AppResult<PathBuf> {
        let valid = batch_id
            .strip_prefix("IB-")
            .is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        if !valid {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_ID",
                "import batch id is not well-formed",
            )));
        }
        Ok(self.import_staging_root().join(batch_id))
    }

    /// Remove a batch staging tree, refusing anything that does not
    /// canonicalize inside the import-staging root.
    fn remove_staging_tree(&self, batch_id: &str) -> AppResult<()> {
        let dir = self.import_staging_dir(batch_id)?;
        let canonical_root = match self.import_staging_root().canonicalize() {
            Ok(root) => root,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(AppError::Export(format!("read staging root: {error}"))),
        };
        match dir.canonicalize() {
            Ok(canonical) => {
                if !canonical.starts_with(&canonical_root) || canonical == canonical_root {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_BATCH_PATH",
                        "batch staging path escapes the staging directory",
                    )));
                }
                std::fs::remove_dir_all(&canonical)
                    .map_err(|error| AppError::Export(format!("remove batch staging: {error}")))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(AppError::Export(format!(
                "read batch staging path: {error}"
            ))),
        }
    }

    fn read_staged_bytes(
        &self,
        batch_id: &str,
        item: &hragents_store::ImportBatchItem,
    ) -> AppResult<Vec<u8>> {
        let dir = self
            .import_staging_dir(batch_id)?
            .join(format!("{:04}", item.position));
        let mut chunks: Vec<(i64, PathBuf)> = std::fs::read_dir(&dir)
            .map_err(|error| AppError::Export(format!("read batch staging: {error}")))?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension().and_then(std::ffi::OsStr::to_str) != Some("chunk") {
                    return None;
                }
                let offset = path
                    .file_stem()
                    .and_then(std::ffi::OsStr::to_str)?
                    .parse()
                    .ok()?;
                Some((offset, path))
            })
            .collect();
        if chunks.is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_EMPTY",
                format!("{} has no staged chunks", item.filename),
            )));
        }
        chunks.sort_by_key(|(offset, _)| *offset);
        let mut bytes = Vec::new();
        for (offset, path) in chunks {
            if offset != bytes.len() as i64 {
                return Err(AppError::Domain(DomainError::validation(
                    "E_BATCH_GAP",
                    format!("{} has a gap at byte {offset}", item.filename),
                )));
            }
            let stored = std::fs::read(&path)
                .map_err(|error| AppError::Export(format!("read batch chunk: {error}")))?;
            let plain = match &self.document_key {
                Some(key) => document_crypto::decrypt(key, &stored)?,
                None => stored,
            };
            bytes.extend(plain);
            if bytes.len() as i64 > MAX_FILE_BYTES {
                return Err(AppError::Domain(DomainError::validation(
                    "E_DOCUMENT_SIZE",
                    format!("{} exceeds the 25 MB limit", item.filename),
                )));
            }
        }
        // The gap check above catches missing middle chunks, but a deleted
        // tail chunk leaves a clean prefix: the reconstructed bytes must
        // still match the staged byte count the database recorded for this
        // item, or commit would silently import a truncated file.
        if bytes.len() as i64 != item.bytes {
            return Err(AppError::Domain(DomainError::validation(
                "E_BATCH_GAP",
                format!(
                    "{} staged bytes are incomplete: expected {} bytes, found {}",
                    item.filename,
                    item.bytes,
                    bytes.len()
                ),
            )));
        }
        Ok(bytes)
    }

    #[allow(clippy::too_many_arguments)]
    fn import_batch_file_bytes(
        &mut self,
        job_id: JobId,
        filename: &str,
        bytes: &[u8],
        batch_id: &str,
        position: i64,
        actor: &AuditActor,
        now: UtcInstant,
    ) -> AppResult<(Candidate, Application, DocumentId, String)> {
        if bytes.is_empty() || bytes.len() as i64 > MAX_FILE_BYTES {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_SIZE",
                format!("{filename} must be between 1 byte and 25 MB"),
            )));
        }
        let safe_name = Path::new(filename)
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("document")
            .to_owned();
        let lower = safe_name.to_lowercase();
        let (kind, mime_type) = if lower.ends_with(".pdf") {
            ("pdf", "application/pdf")
        } else if lower.ends_with(".docx") {
            (
                "docx",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            )
        } else if lower.ends_with(".txt") {
            ("txt", "text/plain")
        } else {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_TYPE",
                format!("{filename} must be a PDF, DOCX, or TXT file"),
            )));
        };
        let magic_ok = match kind {
            "pdf" => bytes.starts_with(b"%PDF-"),
            "docx" => {
                bytes.len() > 4
                    && bytes[0] == b'P'
                    && bytes[1] == b'K'
                    && bytes[2] == 0x03
                    && bytes[3] == 0x04
            }
            _ => bytes.iter().all(|byte| *byte != 0),
        };
        if !magic_ok {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_TYPE",
                format!("{filename} does not look like a {}", kind.to_uppercase()),
            )));
        }
        let sha256 = hragents_core::audit::hex_sha256(bytes);
        if self.store.document_exists_by_sha256(&sha256)? {
            return Err(AppError::Domain(DomainError::validation(
                "E_DUPLICATE",
                format!("{filename} was already imported"),
            )));
        }
        let stem = Path::new(&safe_name)
            .file_stem()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or("Candidate")
            .replace(['_', '-'], " ")
            .trim()
            .to_owned();
        let name = if stem.is_empty() {
            "Candidate".into()
        } else {
            stem
        };
        let mut candidate = Candidate::new(name, "batch", now);
        candidate.consent = ConsentStatus::Pending;
        // Real name/email from the document itself when the offline
        // text layer can read it: compiled pipelines used to show
        // filename stems ("john doe cv") until scoring ran. Local
        // deterministic extraction heuristics are not model
        // processing, so recruitment consent does not gate this.
        if let Ok(text) = documents_text::extract_text(&safe_name, bytes) {
            if candidate.email.is_none() {
                candidate.email = extract_email(&text);
            }
            if let Some(extracted_name) = extract_name(&text) {
                candidate.full_name = extracted_name;
            }
        }
        let document_id = DocumentId::new();
        let extension = Path::new(&safe_name)
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .map(|ext| format!(".{}", ext.to_lowercase()))
            .unwrap_or_default();
        let path = self.documents_dir.join(format!("{document_id}{extension}"));
        let on_disk = match &self.document_key {
            Some(key) => document_crypto::encrypt(key, bytes)?,
            None => bytes.to_vec(),
        };
        hragents_store::security::write_blob_durably(&path, &on_disk).map_err(AppError::Export)?;
        if let Err(error) = hragents_store::security::protect_path(&path) {
            let _ = std::fs::remove_file(&path);
            return Err(AppError::Export(error));
        }
        let stored = Document {
            id: document_id,
            owner_type: DocumentOwnerType::Candidate,
            owner_id: candidate.id.to_string(),
            filename: safe_name,
            mime_type: mime_type.into(),
            sha256: sha256.clone(),
            size_bytes: bytes.len() as i64,
            status: DocumentStatus::Pending,
            expires_on: None,
            uploaded_at: now,
            verified_at: None,
            verified_by: None,
            rejection_reason: None,
            tags: vec!["batch".into()],
        };
        let mut application = Application::new(candidate.id, job_id, now);
        application.stage = ApplicationStage::Imported;
        let subject = candidate.id.to_string();
        let application_id = application.id.to_string();
        let document_label = stored.id.to_string();
        let candidate_id = candidate.id.to_string();
        let mut candidate_for_save = candidate.clone();
        candidate_for_save.document_ids.push(stored.id);
        if let Err(error) = self.store.transact(|tx| {
            tx.save_document(&stored, &path.display().to_string())?;
            tx.save_candidate(&candidate_for_save)?;
            tx.save_application(&application)?;
            tx.append_audit(
                actor,
                "candidate.imported",
                "candidate",
                &subject,
                serde_json::json!({
                    "application_id": application_id,
                    "job_id": job_id.to_string(),
                    "batch": batch_id,
                    "sha256": sha256,
                }),
                now,
            )?;
            tx.update_import_batch_item_outcome(
                batch_id,
                position,
                Some(&sha256),
                "imported",
                None,
                None,
                Some(&document_label),
                Some(&candidate_id),
                Some(&application_id),
                now,
            )?;
            Ok(())
        }) {
            let _ = std::fs::remove_file(&path);
            return Err(error.into());
        }
        candidate.document_ids.push(stored.id);
        Ok((candidate, application, stored.id, sha256))
    }

    /// Record consent for every imported candidate in a batch. This is the
    /// bulk action the batch workflow needs; it is still explicit and audited
    /// per candidate, never implied by importing a file.
    pub fn grant_batch_consent(&mut self, batch_id: &str) -> AppResult<usize> {
        let now = UtcInstant::now();
        // Same admin lane as single-record `grant_consent`: flipping a
        // candidate's processing switch is an HR/full-access act.
        self.require_role(&[Role::HrOperator, Role::HrAdmin])?;
        self.require_active()?;
        let items = self
            .store
            .list_import_batch_items(batch_id)?
            .into_iter()
            .filter(|item| item.status == "imported")
            .collect::<Vec<_>>();
        let mut granted = 0usize;
        for item in items {
            let Some(candidate_id) = item.candidate_id.as_deref() else {
                continue;
            };
            let candidate_id: hragents_core::ids::CandidateId =
                candidate_id.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_BATCH_CANDIDATE",
                        "batch item has an invalid candidate id",
                    ))
                })?;
            let mut candidate = self.store().candidate(candidate_id)?;
            if candidate.consent == ConsentStatus::Granted {
                continue;
            }
            let mut record = ConsentRecord::new(
                SubjectType::Candidate,
                candidate.id.to_string(),
                ConsentPurpose::Recruitment,
                "batch intake",
                now,
            );
            record.grant(now)?;
            candidate.consent = ConsentStatus::Granted;
            let actor = self.actor()?;
            let subject_id = candidate.id.to_string();
            let record_id = record.id.to_string();
            self.store_mut().transact(|tx| {
                tx.save_consent(&record)?;
                tx.save_candidate(&candidate)?;
                tx.append_audit(
                    &actor,
                    "consent.granted",
                    "candidate",
                    &subject_id,
                    serde_json::json!({
                        "purpose": "recruitment",
                        "source": "batch intake",
                        "consent_id": record_id,
                    }),
                    now,
                )?;
                Ok(())
            })?;
            granted += 1;
        }
        Ok(granted)
    }

    /// Score every imported CV in a batch from the stored, decrypted document.
    /// Candidates without consent are skipped, not silently scored. Each
    /// evaluation and its receipt is one transaction.
    pub fn score_import_batch(&mut self, batch_id: &str) -> AppResult<BatchScoreOutcome> {
        let now = UtcInstant::now();
        self.require_active()?;
        let job_id: JobId = self
            .store
            .import_batch_source(batch_id)?
            .parse()
            .map_err(|_| {
                AppError::Domain(DomainError::validation(
                    "E_BATCH_JOB",
                    "batch has an invalid job reference",
                ))
            })?;
        let rubric = self.store().job_rubric(job_id)?.ok_or_else(|| {
            AppError::Domain(DomainError::validation(
                "E_BATCH_RUBRIC",
                "save a rubric for this job before scoring the batch",
            ))
        })?;
        let items = self
            .store
            .list_import_batch_items(batch_id)?
            .into_iter()
            .filter(|item| item.status == "imported")
            .collect::<Vec<_>>();
        let mut scored = 0usize;
        let mut skipped_no_consent = 0usize;
        let mut failed = 0usize;
        for item in items {
            let Some(application_id) = item.application_id.as_deref() else {
                failed += 1;
                continue;
            };
            let Some(document_id) = item.document_id.as_deref() else {
                failed += 1;
                continue;
            };
            let application_id: hragents_core::ids::ApplicationId =
                application_id.parse().map_err(|_| {
                    AppError::Domain(DomainError::validation(
                        "E_BATCH_APPLICATION",
                        "batch item has an invalid application id",
                    ))
                })?;
            let document_id: DocumentId = document_id.parse().map_err(|_| {
                AppError::Domain(DomainError::validation(
                    "E_BATCH_DOCUMENT",
                    "batch item has an invalid document id",
                ))
            })?;
            let application = self.store().application(application_id)?;
            let mut candidate = self.store().candidate(application.candidate_id)?;
            if !candidate.consent.permits_processing() {
                skipped_no_consent += 1;
                continue;
            }
            let document = self.store().document(document_id)?;
            let path = self.store().document_path(document_id)?;
            let bytes = match self.verified_document_bytes(&document, &path) {
                Ok(bytes) => bytes,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            let text = match documents_text::extract_text(&document.filename, &bytes) {
                Ok(text) => text,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            if candidate.email.is_none() {
                candidate.email = extract_email(&text);
            }
            if candidate.source == "batch"
                && let Some(name) = extract_name(&text)
            {
                candidate.full_name = name;
            }
            let extracted = match KeywordExtractor::new().extract(&ExtractionRequest {
                document_text: text,
                document_id: Some(document_id),
                dimensions: rubric.dimensions.clone(),
            }) {
                Ok(extracted) => extracted,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            let evaluation = match Evaluation::from_runs(
                application.id,
                &rubric,
                &extracted.runs,
                extracted.evidence,
                now,
            ) {
                Ok(evaluation) => evaluation,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            let actor = self.actor()?;
            let subject_id = application.id.to_string();
            let result = self.store_mut().transact(|tx| {
                tx.save_candidate(&candidate)?;
                tx.save_evaluation(&evaluation)?;
                tx.append_audit(
                    &actor,
                    "candidate.extracted",
                    "application",
                    &subject_id,
                    serde_json::json!({
                        "candidate_id": candidate.id.to_string(),
                        "document_id": document_id.to_string(),
                        "overall_bp": evaluation.overall_bp,
                        "sigma_bp": evaluation.sigma_bp,
                        "evidence": evaluation.evidence.len(),
                        "extractor": "keyword-offline-v1",
                        "batch_id": batch_id,
                    }),
                    now,
                )?;
                Ok(())
            });
            match result {
                Ok(()) => scored += 1,
                Err(_) => failed += 1,
            }
        }
        Ok(BatchScoreOutcome {
            scored,
            skipped_no_consent,
            failed,
        })
    }
}

fn extract_email(text: &str) -> Option<String> {
    text.split_whitespace()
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

fn extract_name(text: &str) -> Option<String> {
    let first = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let before_contact = first.split(['—', '|', '–']).next().unwrap_or(first).trim();
    let words: Vec<&str> = before_contact.split_whitespace().collect();
    if !(2..=5).contains(&words.len()) {
        return None;
    }
    let looks_like_name = words.iter().all(|word| {
        word.chars()
            .all(|character| character.is_alphabetic() || character == '.' || character == '\'')
    }) && !before_contact.to_lowercase().contains("curriculum")
        && !before_contact.to_lowercase().contains("resume");
    looks_like_name.then(|| before_contact.to_owned())
}

fn classify_batch_error(error: &AppError) -> (String, Option<String>, Option<String>) {
    match error {
        AppError::Domain(domain) if domain.code() == "E_DUPLICATE" => (
            "duplicate".into(),
            Some("E_DUPLICATE".into()),
            Some(domain.to_string()),
        ),
        _ => (
            "failed".into(),
            Some(error.code().to_owned()),
            Some(error.to_string()),
        ),
    }
}

fn outcome_from_item(item: &hragents_store::ImportBatchItem) -> BatchItemOutcome {
    BatchItemOutcome {
        filename: item.filename.clone(),
        status: item.status.clone(),
        candidate_id: item.candidate_id.clone(),
        application_id: item.application_id.clone(),
        document_id: item.document_id.clone(),
        error_code: item.error_code.clone(),
        error_detail: item.error_detail.clone(),
    }
}

fn item_view(item: hragents_store::ImportBatchItem) -> ImportBatchItemView {
    ImportBatchItemView {
        filename: item.filename,
        status: item.status,
        sha256: item.sha256,
        bytes: item.bytes,
        candidate_id: item.candidate_id,
        application_id: item.application_id,
        document_id: item.document_id,
        error_code: item.error_code,
        error_detail: item.error_detail,
    }
}
