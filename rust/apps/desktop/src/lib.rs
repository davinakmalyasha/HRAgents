//! Tauri 2.13 command surface. Every command delegates to `hragents-ipc`; no
//! business rule lives here. Writes go through the single `AppService` (the
//! only SQLite writer); reads may use a separate read-path `Store`.

mod session_guard;

use hragents_core::hiring::{Application, Evidence, Rubric, RunScores};
use hragents_core::ids::{
    ApplicationId, DocumentId, EmployeeId, JobId, LeaveRequestId, LeaveTypeId, LoanId,
    PayrollRunId, RateTableId,
};
use hragents_core::leave::{LeaveBalance, LeaveType};
use hragents_core::payroll::{PayrollKind, PayrollRun, RateTable};
use hragents_core::people::{Document, DocumentOwnerType, Employee, OnboardingPlan};
use hragents_core::statutory::StatutoryReview;
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    AnnualReportExport, AppError, AppService, AttendanceCsvOutcome, BatchFileMeta, BatchOutcome,
    BatchScoreOutcome, BatchStageProgress, CompanyProfileView, CreateContractInput,
    CreateEmployeeInput, EmployeeCsvOutcome, EvaluationView, ImportBatchView, ImportCandidateInput,
    LeaveView, PayrollDecision, PayrollPeriodInfo, PayrollView, PayslipView, RecordLeaveInput,
    RecordStatutoryReviewInput, SearchView, SessionView, SetCompensationInput, SetupInput,
    StatutoryPacketExport, TodayView, UpdateEmployeeInput,
};
use serde::Serialize;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use zeroize::Zeroizing;

mod growth_commands;
use growth_commands::*;
mod compliance_commands;
use compliance_commands::*;
mod hiring_commands;
use hiring_commands::*;
mod portal_commands;
use portal_commands::*;

type ServiceSlot = Arc<Mutex<Option<AppService>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppMode {
    Setup,
    Login,
    Legacy,
    Recovery,
    Locked,
    Unlocked,
}

#[derive(Clone)]
struct LockedSession {
    session: SessionView,
    username: String,
}

pub(crate) struct AppState {
    inner: Arc<AppStateInner>,
}

pub(crate) struct AppStateInner {
    service: ServiceSlot,
    data_dir: PathBuf,
    db_path: PathBuf,
    mode: Mutex<AppMode>,
    locked: Mutex<Option<LockedSession>>,
    company: Mutex<Option<String>>,
    app_handle: OnceLock<AppHandle>,
    last_activity: Mutex<Instant>,
    idle_limit_minutes: AtomicU64,
    pending_legacy_import: Mutex<Option<PathBuf>>,
    // Zeroized on lock: dropping the guard wipes the key material instead of
    // leaving it in freed heap memory.
    database_key: Mutex<Option<Zeroizing<String>>>,
    read_store: Mutex<Option<hragents_store::Store>>,
    operations: Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>,
    /// Set at startup when a backup-restore journal is left behind by a
    /// crash. Login stays blocked until the snapshot is repaired or the
    /// journal is cleared by `repair_interrupted_restore`.
    restore_interrupted: Mutex<Option<String>>,
    /// Canonical paths the native file dialogs have approved for this
    /// session (save dialogs for exports/backups, open dialogs for
    /// restore/legacy import). Export commands refuse any other path, so
    /// a compromised renderer cannot turn an export into an arbitrary
    /// file overwrite. Entries are single-use.
    approved_paths: Mutex<std::collections::HashSet<PathBuf>>,
    /// Employee attendance portal server manager (LAN HTTP server while
    /// the app is open and unlocked; bound to the configured port).
    portal: Mutex<portal_commands::PortalManagerState>,
}

impl std::ops::Deref for AppState {
    type Target = AppStateInner;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl AppState {
    pub(crate) fn handle(&self) -> Arc<AppStateInner> {
        Arc::clone(&self.inner)
    }
}

impl AppStateInner {
    /// Canonicalise a dialog-approved path. `canonicalize` needs the file
    /// to exist (save dialogs may name a new file), so for missing files
    /// we canonicalise the parent and re-join the file name.
    fn canonical_approved(path: &std::path::Path) -> CmdResult<PathBuf> {
        if let Ok(found) = path.canonicalize() {
            return Ok(found);
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        let name = path.file_name().ok_or_else(|| CommandError {
            code: "E_PATH".into(),
            message: "the chosen path has no file name".into(),
        })?;
        match parent {
            Some(parent) => Ok(parent
                .canonicalize()
                .map_err(|error| CommandError {
                    code: "E_PATH".into(),
                    message: format!("cannot resolve the chosen folder: {error}"),
                })?
                .join(name)),
            None => Ok(std::env::current_dir()
                .map_err(|error| CommandError {
                    code: "E_PATH".into(),
                    message: format!("cannot resolve the current folder: {error}"),
                })?
                .join(name)),
        }
    }

    fn approve_path(&self, path: &std::path::Path) -> CmdResult<PathBuf> {
        let canonical = Self::canonical_approved(path)?;
        let mut guard = self.approved_paths.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?;
        guard.insert(canonical.clone());
        Ok(canonical)
    }

    /// Consume a previously dialog-approved path. Single-use: an export
    /// may write to the path exactly once per dialog approval.
    fn take_approved_path(&self, raw: &str) -> CmdResult<PathBuf> {
        let candidate = Self::canonical_approved(std::path::Path::new(raw))?;
        let mut guard = self.approved_paths.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?;
        if guard.remove(&candidate) {
            Ok(candidate)
        } else {
            Err(CommandError {
                code: "E_PATH_NOT_CHOSEN".into(),
                message: "choose the destination with the file dialog first".into(),
            })
        }
    }

    fn mode(&self) -> AppMode {
        *self.mode.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn set_mode(&self, mode: AppMode) {
        if let Ok(mut guard) = self.mode.lock() {
            *guard = mode;
        }
        if mode == AppMode::Unlocked {
            self.touch();
        }
    }

    fn company(&self) -> Option<String> {
        self.company.lock().ok().and_then(|guard| guard.clone())
    }

    fn set_company(&self, company: Option<String>) {
        if let Ok(mut guard) = self.company.lock() {
            *guard = company;
        }
    }

    /// Lock the session in Rust. Used by the manual command, the idle guard,
    /// and the OS suspend/session-lock callbacks, which may run while the
    /// webview is frozen and cannot receive an event. The lock state is set
    /// before the audit receipt; an audit failure must never leave the app
    /// unlocked.
    /// Single-use dialog approvals and the pending legacy-import pick belong
    /// to the session that created them: a path approved before lock/logout
    /// must not be spendable by the next session or operator.
    fn clear_session_transients(&self) {
        if let Ok(mut approved) = self.approved_paths.lock() {
            approved.clear();
        }
        if let Ok(mut pending) = self.pending_legacy_import.lock() {
            *pending = None;
        }
    }

    pub(crate) fn lock_now(&self, reason: &str) -> Result<(), String> {
        if let Ok(mut portal) = self.portal.lock() {
            portal.stop();
        }
        let mut guard = self
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(mut service) = guard.take() else {
            if let Ok(mut key) = self.database_key.lock() {
                *key = None;
            }
            if let Ok(mut store) = self.read_store.lock() {
                *store = None;
            }
            if let Ok(mut operations) = self.operations.lock() {
                operations.clear();
            }
            self.clear_session_transients();
            if self.mode() == AppMode::Unlocked {
                self.set_mode(AppMode::Login);
            }
            return Ok(());
        };
        let session = service.current_session().ok();
        let username = service.session_username().unwrap_or_default().to_owned();
        let locked = if let Some(mut session) = session {
            session.locked = true;
            *self
                .locked
                .lock()
                .unwrap_or_else(|error| error.into_inner()) =
                Some(LockedSession { session, username });
            self.set_mode(AppMode::Locked);
            true
        } else {
            *self
                .locked
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = None;
            self.set_mode(AppMode::Login);
            false
        };
        // Best effort: the lock state and closed service are the security
        // boundary, not the receipt.
        let _ =
            service.record_security_event("session.lock", serde_json::json!({"trigger": reason}));
        if let Ok(mut key) = self.database_key.lock() {
            *key = None;
        }
        if let Ok(mut store) = self.read_store.lock() {
            *store = None;
        }
        if let Ok(mut operations) = self.operations.lock() {
            operations.clear();
        }
        self.clear_session_transients();
        drop(service);
        drop(guard);
        self.emit_locked(reason, !locked);
        Ok(())
    }

    fn emit_locked(&self, reason: &str, reauth_required: bool) {
        if let Some(app) = self.app_handle.get() {
            let _ = app.emit(
                "session-locked",
                serde_json::json!({
                    "reason": reason,
                    "reauth_required": reauth_required,
                }),
            );
        }
    }

    fn touch(&self) {
        if let Ok(mut last) = self.last_activity.lock() {
            *last = Instant::now();
        }
    }

    fn remember_database_key(&self, key: &str) {
        if let Ok(mut guard) = self.database_key.lock() {
            *guard = Some(Zeroizing::new(key.to_owned()));
        }
    }

    fn idle_limit(&self) -> Duration {
        let minutes = match self.idle_limit_minutes.load(Ordering::Relaxed) {
            0 => 15,
            value => value,
        };
        Duration::from_secs(minutes.saturating_mul(60))
    }

    fn idle_elapsed(&self) -> Duration {
        self.last_activity
            .lock()
            .map(|last| last.elapsed())
            .unwrap_or_default()
    }

    fn should_idle_lock(&self) -> bool {
        self.mode() == AppMode::Unlocked && self.idle_elapsed() >= self.idle_limit()
    }

    fn locked_session(&self) -> Option<SessionView> {
        self.locked
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|locked| locked.session.clone()))
    }

    fn with_read_store<T>(
        &self,
        action: impl FnOnce(&hragents_store::Store) -> Result<T, AppError>,
    ) -> CmdResult<T> {
        if self.mode() != AppMode::Unlocked {
            return Err(CommandError {
                code: "E_LOCKED".into(),
                message: "the app is locked; unlock it first".into(),
            });
        }
        // The mode flag alone cannot prove the session is still live: the
        // 12h absolute expiry is enforced lazily by the service, so an
        // expired-but-unpolled session would keep serving reads here. Fail
        // closed on expiry and drop to the login gate like `current_session`.
        {
            let mut guard = self.service.lock().map_err(|_| CommandError {
                code: "E_STATE".into(),
                message: "state is poisoned".into(),
            })?;
            let Some(service) = guard.as_mut() else {
                self.set_mode(AppMode::Login);
                return Err(CommandError {
                    code: "E_UNAUTHENTICATED".into(),
                    message: "sign in to open the database".into(),
                });
            };
            if let Err(error) = service.current_session() {
                if error.code() == "E_UNAUTHENTICATED" {
                    *guard = None;
                    if let Ok(mut key) = self.database_key.lock() {
                        *key = None;
                    }
                    if let Ok(mut store) = self.read_store.lock() {
                        *store = None;
                    }
                    self.set_mode(AppMode::Login);
                }
                return Err(error.into());
            }
        }
        let mut guard = self.read_store.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "read store is poisoned".into(),
        })?;
        if guard.is_none() {
            let key = self
                .database_key
                .lock()
                .ok()
                .and_then(|guard| guard.clone());
            let store = match key.as_deref() {
                Some(key) => hragents_store::Store::open_read_only_encrypted(&self.db_path, key),
                None => hragents_store::Store::open_read_only(&self.db_path),
            }
            .map_err(|error| CommandError {
                code: "E_READ_STORE".into(),
                message: format!("open read-only database: {error}"),
            })?;
            *guard = Some(store);
        }
        action(guard.as_ref().expect("read store")).map_err(Into::into)
    }

    pub(crate) fn search_readonly(&self, query: &str) -> CmdResult<SearchView> {
        self.with_read_store(|store| hragents_ipc::search_store(store, query))
    }

    pub(crate) fn with_service_sync<T>(
        &self,
        action: impl FnOnce(&mut AppService) -> Result<T, AppError>,
    ) -> CmdResult<T> {
        self.with_service_inner(action, true)
    }

    /// Like `with_service_sync` but does NOT count as operator activity:
    /// for meta/polling commands (app_info, notifications) whose periodic
    /// renderer calls would otherwise defeat the idle lock forever.
    pub(crate) fn with_service_sync_no_touch<T>(
        &self,
        action: impl FnOnce(&mut AppService) -> Result<T, AppError>,
    ) -> CmdResult<T> {
        self.with_service_inner(action, false)
    }

    fn with_service_inner<T>(
        &self,
        action: impl FnOnce(&mut AppService) -> Result<T, AppError>,
        touch_activity: bool,
    ) -> CmdResult<T> {
        let mut guard = self.service.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?;
        let service = guard.as_mut().ok_or_else(|| {
            let mode = self.mode();
            if mode == AppMode::Recovery {
                CommandError {
                    code: "E_RECOVERY_REQUIRED".into(),
                    message: "the database is locked; recover it with the recovery key".into(),
                }
            } else if mode == AppMode::Locked {
                CommandError {
                    code: "E_LOCKED".into(),
                    message: "the app is locked; unlock it first".into(),
                }
            } else {
                CommandError {
                    code: "E_UNAUTHENTICATED".into(),
                    message: "sign in to open the database".into(),
                }
            }
        })?;
        if self
            .database_key
            .lock()
            .map(|key| key.is_none())
            .unwrap_or(false)
        {
            let key = service
                .database_key()
                .map(|key| Zeroizing::new(key.to_owned()));
            if let Ok(mut guard) = self.database_key.lock()
                && guard.is_none()
            {
                *guard = key;
            }
        }
        if self.idle_limit_minutes.load(Ordering::Relaxed) == 0 {
            let minutes = service
                .store()
                .setting("security.idle_lock_minutes")
                .ok()
                .flatten()
                .and_then(|value| value.as_u64())
                .unwrap_or(15)
                .clamp(1, 120);
            self.idle_limit_minutes.store(minutes, Ordering::Relaxed);
        }
        if touch_activity {
            self.touch();
        }
        let result = action(service);
        if result.is_ok()
            && let Err(error) = service.refresh_audit_anchor()
        {
            hragents_core::logging::warn("audit", &format!("anchor refresh failed: {error}"));
        }
        result.map_err(Into::into)
    }
}

/// [`hragents_ipc::agent_helpers::AgentTurnLock`] over the shared service
/// slot: each locked phase of an agent turn acquires the mutex briefly via
/// `with_service_sync`, so the long provider waits between phases hold
/// nothing and `lock_now` stays responsive mid-turn.
struct DesktopTurnLock {
    handle: Arc<AppStateInner>,
}

impl hragents_ipc::agent_helpers::AgentTurnLock for DesktopTurnLock {
    fn with_service<R>(
        &mut self,
        action: impl FnOnce(&mut AppService) -> Result<R, hragents_ipc::AppError>,
    ) -> Result<R, hragents_ipc::AppError> {
        self.handle.with_service_sync(action).map_err(|error| {
            match error.code.as_str() {
                // Locked / signed-out mid-turn: the turn must not persist
                // into a locked database; surface as unauthenticated.
                "E_LOCKED" | "E_RECOVERY_REQUIRED" | "E_UNAUTHENTICATED" => {
                    hragents_ipc::AppError::Unauthenticated
                }
                _ => hragents_ipc::AppError::Setup {
                    code: "E_STATE",
                    message: error.message,
                },
            }
        })
    }
}

/// Shared handle that lets the background scheduler drive the same
/// single-connection AppService the commands use. Jobs run under the
/// unlocked operator session when one exists; when the app is locked they
/// fail fast and log, never blocking the loop.
struct SharedBackend {
    service: ServiceSlot,
    data_dir: PathBuf,
}

impl SharedBackend {
    fn with<T>(
        &mut self,
        action: impl FnOnce(&mut AppService) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut guard = self
            .service
            .lock()
            .map_err(|_| "state is poisoned".to_owned())?;
        let service = guard
            .as_mut()
            .ok_or_else(|| "database is locked for recovery".to_owned())?;
        let result = action(service);
        if result.is_ok()
            && let Err(error) = service.refresh_audit_anchor()
        {
            hragents_core::logging::warn("audit", &format!("anchor refresh failed: {error}"));
        }
        result
    }
}

impl hragents_ipc::scheduler::JobBackend for SharedBackend {
    fn run_retention_sweep(&mut self) -> Result<usize, String> {
        self.with(|service| {
            service
                .retention_sweep(hragents_core::time::BusinessDate::today())
                .map(|due| due.len())
                .map_err(|error| error.to_string())
        })
    }

    fn run_offer_sweep(&mut self) -> Result<usize, String> {
        self.with(|service| {
            // Housekeeping receipts name the scheduler job, not whichever
            // operator happens to be signed in.
            let actor = hragents_core::audit::AuditActor::system("scheduler");
            let today = hragents_core::time::BusinessDate::today();
            let offers = service
                .sweep_expired_offers_with_actor(today, &actor)
                .map_err(|error| error.to_string())?;
            let approvals = service
                .sweep_expired_approvals_with_actor(today, &actor)
                .map_err(|error| error.to_string())?;
            Ok(offers + approvals)
        })
    }

    fn run_backup(&mut self) -> Result<u64, String> {
        auto_backup_path(&self.data_dir).and_then(|dest| self.run_backup_to(&dest))
    }

    fn run_backup_to(&mut self, dest: &std::path::Path) -> Result<u64, String> {
        // Auto backups are full sets: encrypted DB, encrypted documents and
        // the password-bound key vault. A DB-only copy is not restorable on a
        // clean machine. Phased (see AppService::backup_prepare): brief
        // locked snapshot, unlocked hashing/zipping, brief locked receipt —
        // the service mutex is never held across the expensive create.
        let prepared = self.with(|service| {
            service
                .backup_prepare(dest)
                .map_err(|error| error.to_string())
        });
        let (staging_dir, db_key) = match prepared {
            Ok(pair) => pair,
            Err(error) => {
                let _ = self.with(|service| {
                    service.record_backup_outcome(false, &error);
                    Ok::<(), String>(())
                });
                return Err(error);
            }
        };
        let documents = self.data_dir.join("documents");
        let created = hragents_ipc::backup_set::create(
            dest,
            &staging_dir.join("hragents.db"),
            &documents,
            Some(&staging_dir.join(hragents_store::keyfile::KEY_FILE_NAME)),
            Some(&staging_dir.join("hragents.keys.json")),
            db_key.as_deref(),
        )
        .map_err(|error| error.to_string());
        let _ = std::fs::remove_dir_all(&staging_dir);
        let result = match created {
            Ok(size) => self.with(|service| {
                let outcome = service
                    .backup_finalize(dest, size)
                    .map_err(|error| error.to_string());
                match &outcome {
                    Ok(_) => service.record_backup_outcome(true, ""),
                    Err(error) => service.record_backup_outcome(false, error),
                }
                outcome.map(|_| size)
            }),
            Err(error) => {
                let _ = self.with(|service| {
                    let _ = service.backup_abort(dest);
                    service.record_backup_outcome(false, &error);
                    Ok::<(), String>(())
                });
                Err(error)
            }
        };
        if result.is_ok() {
            prune_auto_backups(&self.data_dir.join("backups"), 7);
        }
        result
    }

    fn run_reminders(&mut self) -> Result<usize, String> {
        // Persist through `sync_notifications`: computing reminders and
        // discarding them (the old behaviour) meant the packaged app's
        // notification list stayed empty forever.
        self.with(|service| {
            service
                .sync_notifications()
                .map_err(|error| error.to_string())
        })
    }

    fn run_outbox(&mut self) -> Result<usize, String> {
        self.with(|service| {
            service
                .outbox_pending()
                .map(|items| items.len())
                .map_err(|error| error.to_string())
        })
    }

    fn run_effect_drain(&mut self) -> Result<usize, String> {
        // Post-commit blob deletions (erasure/anonymize effects) must not
        // wait for the next sign-in: the hourly scheduler drains them.
        self.with(|service| {
            service
                .drain_pending_effects(hragents_core::time::UtcInstant::now())
                .map_err(|error| error.to_string())
        })
    }

    fn verify_audit(&self) -> Result<usize, String> {
        let mut guard = self
            .service
            .lock()
            .map_err(|_| "state is poisoned".to_owned())?;
        let service = guard
            .as_mut()
            .ok_or_else(|| "database is locked for recovery".to_owned())?;
        let anchor = service
            .audit_anchor_status()
            .map_err(|error| error.to_string())?;
        if !matches!(
            anchor.state,
            hragents_store::audit_anchor::AuditAnchorState::Ok
        ) {
            return Err(format!("audit anchor: {}", anchor.detail));
        }
        let entries = service
            .audit_verify_fast()
            .map(|(verification, _through)| verification.entries)
            .map_err(|error| error.to_string())?;
        service
            .refresh_audit_anchor()
            .map_err(|error| error.to_string())?;
        Ok(entries)
    }
}

/// True when the encrypted database opens with the keyfile key but
/// holds no operators — the fingerprint of a first-run setup that
/// crashed after writing the keyfile/opening the DB but before
/// enrolling the first operator. Any doubt (plaintext legacy DB,
/// unreadable key) answers false so genuine Legacy installs keep
/// their login path.
fn database_has_no_operators(data_dir: &std::path::Path, db_path: &std::path::Path) -> bool {
    let Ok(key) = hragents_store::keyfile::unlock_key_for(data_dir, db_path) else {
        return false;
    };
    let Ok(store) = hragents_store::Store::open_encrypted(db_path, &key) else {
        return false;
    };
    store
        .list_operators()
        .is_ok_and(|operators| operators.is_empty())
}

fn auto_backup_path(data_dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let dir = data_dir.join("backups");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("create backup dir {}: {error}", dir.display()))?;
    hragents_store::security::protect_dir(&dir)?;
    // Unique per attempt: a crashed attempt leaves a complete-but-
    // unaudited archive behind, and a date-only name would make every
    // retry that day collide with the orphan (create refuses existing
    // paths) — silently disabling the safety net.
    let stamp = hragents_core::ids::DocumentId::new()
        .as_uuid()
        .simple()
        .to_string();
    Ok(dir.join(format!(
        "hragents-auto-{}-{}.hrbackup",
        hragents_core::time::BusinessDate::today(),
        &stamp[..6]
    )))
}

/// Run the sign-in housekeeping (snapshot pruning, effect drain, daily
/// auto-backup) on a detached thread AFTER the session is established:
/// at big-company scale a backup set is minutes of hashing/copying and
/// must never freeze the sign-in moment. Best-effort by design.
fn spawn_auto_backup(state: &AppState) {
    let handle = state.handle();
    std::thread::spawn(move || {
        maybe_auto_backup(&AppState { inner: handle });
    });
}

/// Run at unlock/setup when the newest full backup is older than 24 hours.
/// Errors are logged, never allowed to block sign-in.
fn maybe_auto_backup(state: &AppState) {
    // Snapshot pruning runs on every sign-in, not only after a successful
    // auto-backup: otherwise a fresh daily backup permanently defers it.
    prune_pre_migration_snapshots(&state.data_dir.join("backups"));
    // Pre-restore snapshots (siblings of the data dir) and pre-import
    // backups are full copies too: prune them on the same policy so
    // erased subjects do not linger in old snapshot sets forever.
    if let Some(parent) = state.data_dir.parent() {
        prune_named_snapshots(
            parent,
            &format!("{}-pre-restore-", data_dir_name(&state.data_dir)),
            "",
            2,
            true,
        );
    }
    prune_named_snapshots(
        &state.data_dir.join("backups"),
        "pre-import-",
        ".hrbackup",
        3,
        false,
    );
    drain_effects_best_effort(state);
    let dir = state.data_dir.join("backups");
    let newest = std::fs::read_dir(&dir).ok().and_then(|entries| {
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_name()?.to_string_lossy().to_string();
                if !name.ends_with(".hrbackup") {
                    return None;
                }
                let modified = entry.metadata().ok()?.modified().ok()?;
                Some((modified, path))
            })
            .max_by_key(|(modified, _)| *modified)
    });
    if let Some((modified, _)) = &newest
        && let Ok(age) = std::time::SystemTime::now().duration_since(*modified)
        && age.as_secs() < 24 * 60 * 60
    {
        return;
    }
    let Ok(dest) = auto_backup_path(&state.data_dir) else {
        return;
    };
    let result = (|| -> Result<(), String> {
        let mut guard = state
            .service
            .lock()
            .map_err(|_| "state is poisoned".to_owned())?;
        let service = guard
            .as_mut()
            .ok_or_else(|| "database is not open".to_owned())?;
        match service.backup_set_system(&dest) {
            Ok(_) => {
                service.record_backup_outcome(true, "");
                Ok(())
            }
            Err(error) => {
                let text = error.to_string();
                service.record_backup_outcome(false, &text);
                Err(text)
            }
        }
    })();
    if let Err(error) = result {
        hragents_core::logging::warn("backup", &format!("automatic backup skipped: {error}"));
        return;
    }
    prune_auto_backups(&dir, 7);
}

fn drain_effects_best_effort(state: &AppState) {
    let result = (|| -> Result<u64, String> {
        let mut guard = state
            .service
            .lock()
            .map_err(|_| "state is poisoned".to_owned())?;
        let service = guard
            .as_mut()
            .ok_or_else(|| "database is not open".to_owned())?;
        service
            .drain_pending_effects(hragents_core::time::UtcInstant::now())
            .map_err(|error| error.to_string())? as u64;
        service
            .purge_ephemeral_data()
            .map_err(|error| error.to_string())
    })();
    if let Err(error) = result {
        hragents_core::logging::warn("outbox", &format!("drain skipped: {error}"));
    }
}

fn prune_auto_backups(dir: &std::path::Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_string_lossy().to_string();
            if !name.starts_with("hragents-auto-") || !name.ends_with(".hrbackup") {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    files.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (_, path) in files.into_iter().skip(keep) {
        let _ = std::fs::remove_file(path);
    }
    prune_pre_migration_snapshots(dir);
}

/// Pre-migration snapshots are full-database copies taken before each
/// schema upgrade. They are a recovery net for the upgrade that just
/// happened, not an archive: keep the newest five, and none older than
/// 180 days, so they cannot accumulate erased-subject PII indefinitely.
fn prune_pre_migration_snapshots(dir: &std::path::Path) {
    const MAX_AGE_SECS: u64 = 180 * 24 * 60 * 60;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut snapshots: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_string_lossy().to_string();
            if !name.starts_with("pre-migration-v") || !name.ends_with(".db") {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    snapshots.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (index, (modified, path)) in snapshots.into_iter().enumerate() {
        let too_old = now
            .duration_since(modified)
            .is_ok_and(|age| age.as_secs() > MAX_AGE_SECS);
        if index >= 5 || too_old {
            let _ = std::fs::remove_file(&path);
            for suffix in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
                    "{}{suffix}",
                    path.display()
                )));
            }
        }
    }
}

/// Prune one named snapshot family (full copies that otherwise retain
/// erased subjects forever): keep the newest `keep`, nothing older than
/// 180 days. Directories are removed recursively, files directly.
fn prune_named_snapshots(
    dir: &std::path::Path,
    prefix: &str,
    suffix: &str,
    keep: usize,
    directories: bool,
) {
    const MAX_AGE_SECS: u64 = 180 * 24 * 60 * 60;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut snapshots: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_dir() != directories {
                return None;
            }
            let name = path.file_name()?.to_string_lossy().to_string();
            if !name.starts_with(prefix) || !name.ends_with(suffix) {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    snapshots.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (index, (modified, path)) in snapshots.into_iter().enumerate() {
        let too_old = now
            .duration_since(modified)
            .is_ok_and(|age| age.as_secs() > MAX_AGE_SECS);
        if index >= keep || too_old {
            if directories {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

struct SchedulerState {
    _shutdown: tokio::sync::watch::Sender<bool>,
}

#[derive(Debug, Serialize)]
pub(crate) struct CommandError {
    pub(crate) code: String,
    pub(crate) message: String,
}

impl From<AppError> for CommandError {
    fn from(error: AppError) -> Self {
        let code = error.code().to_owned();
        // Raw store/SQL messages leak paths, SQL text, and table names to
        // the renderer. Export/agent errors likewise embed filesystem
        // paths and expected/got hashes. Log details locally; show a
        // generic message keyed by the (localized) error code.
        let message = match &error {
            AppError::Store(_) => {
                hragents_core::logging::error(
                    "store",
                    &format!("store error (redacted for renderer): {error}"),
                );
                "the database operation failed; see the local log for details".to_owned()
            }
            AppError::Export(_) => {
                hragents_core::logging::error(
                    "export",
                    &format!("export error (redacted for renderer): {error}"),
                );
                "the file operation failed; see the local log for details".to_owned()
            }
            AppError::Agent(_) => {
                hragents_core::logging::error(
                    "agent",
                    &format!("agent error (redacted for renderer): {error}"),
                );
                "the assistant operation failed; see the local log for details".to_owned()
            }
            _ => error.to_string(),
        };
        Self { code, message }
    }
}

impl From<hragents_store::StoreError> for CommandError {
    fn from(error: hragents_store::StoreError) -> Self {
        hragents_core::logging::error(
            "store",
            &format!("store error (redacted for renderer): {error}"),
        );
        Self {
            code: "E_KEY".into(),
            message: "the database operation failed; see the local log for details".into(),
        }
    }
}

pub(crate) type CmdResult<T> = Result<T, CommandError>;

pub(crate) fn with_service<T>(
    state: &State<'_, AppState>,
    action: impl FnOnce(&mut AppService) -> Result<T, AppError>,
) -> CmdResult<T> {
    state.with_service_sync(action)
}

/// Polling/meta variant: does not reset the idle-lock activity clock.
pub(crate) fn with_service_no_touch<T>(
    state: &State<'_, AppState>,
    action: impl FnOnce(&mut AppService) -> Result<T, AppError>,
) -> CmdResult<T> {
    state.with_service_sync_no_touch(action)
}

/// Run a service action on a blocking thread (provider/network-bound
/// commands): the Tauri async runtime stays responsive while the action
/// runs, instead of parking a webview command thread for the whole call.
async fn with_service_blocking<T: Send + 'static>(
    state: &AppState,
    action: impl FnOnce(&mut AppService) -> Result<T, AppError> + Send + 'static,
) -> CmdResult<T> {
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || handle.with_service_sync(action))
        .await
        .map_err(|error| CommandError {
            code: "E_JOIN".into(),
            message: format!("background task failed: {error}"),
        })?
}

pub(crate) fn parse_id<T: FromStr>(raw: &str) -> CmdResult<T>
where
    T::Err: std::fmt::Display,
{
    raw.parse().map_err(|error: T::Err| CommandError {
        code: "E_ID".into(),
        message: error.to_string(),
    })
}

#[derive(Debug, Serialize)]
struct AppInfo {
    name: &'static str,
    version: String,
    company: Option<String>,
    setup_required: bool,
    /// Signed-in operator's role, or null before sign-in / while locked.
    /// (Previously hardcoded "hr_operator" — a false claim pre-auth.)
    role: Option<String>,
    recovery_required: bool,
    /// Snapshot directory of an interrupted backup restore, if one was found
    /// at startup. The UI routes to recovery/repair while this is set.
    restore_interrupted: Option<String>,
}

#[derive(Debug, Serialize)]
struct RestoreOutcome {
    snapshot_path: String,
    audit_entries: usize,
    documents: usize,
}

/// Journal the desktop restore writes beside the data directory before moving
/// anything. A leftover journal means a crash interrupted a restore; the
/// snapshot path inside tells repair where the pre-restore set lives.
/// Write + fsync the file and (best-effort) its parent directory, so a
/// power loss cannot resurrect a half-moved tree with a lost journal —
/// the journal is the repair trigger for interrupted restores.
/// Copy a file and flush it to disk before returning: snapshot copies
/// are only trusted (sentinel/rollback) once their bytes are durable.
fn copy_file_synced(
    source: &std::path::Path,
    destination: &std::path::Path,
) -> std::io::Result<u64> {
    // Copy through the writer handle and sync it (a read-only reopen +
    // sync is denied on Windows, and fs::copy can carry restrictive ACLs).
    let mut input = std::fs::File::open(source)?;
    let mut output = std::fs::File::create(destination)?;
    let copied = std::io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(copied)
}

fn write_file_synced(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::File::create(path).map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);
    if let Some(parent) = path.parent()
        && let Ok(dir) = std::fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
    Ok(())
}

fn data_dir_name(data_dir: &std::path::Path) -> &str {
    data_dir
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("hragents")
}

/// Collision-proof restore stamp: millisecond time plus random suffix, so
/// concurrent/rapid restores never share staging or snapshot directories.
fn restore_stamp() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let random = hragents_store::keyvault::generate_key().unwrap_or_default();
    format!("{millis}-{}", &random[..random.len().min(8)])
}

fn restore_journal_path(data_dir: &std::path::Path, stamp: &str) -> std::path::PathBuf {
    let parent = data_dir.parent().unwrap_or(std::path::Path::new("."));
    parent.join(format!(
        "{}-restore-{stamp}.journal.json",
        data_dir_name(data_dir)
    ))
}

/// Journals belonging to THIS data directory only. The parent directory is
/// shared by every install on the machine, so discovery must be scoped by
/// the data-dir name prefix, not any `-restore-` substring.
fn find_restore_journals(data_dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Some(parent) = data_dir.parent() else {
        return Vec::new();
    };
    let prefix = format!("{}-restore-", data_dir_name(data_dir));
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".journal.json"))
        })
        .collect()
}

/// Validate a journal-supplied staging/snapshot path before acting on it:
/// it must be a sibling of this data directory with the expected naming
/// pattern. The journal is unauthenticated JSON; acting on its raw paths
/// (e.g. `remove_dir_all`) would let a planted journal aim deletion at
/// arbitrary directories.
fn validated_restore_sibling(
    data_dir: &std::path::Path,
    raw: &str,
    snapshot: bool,
) -> Option<std::path::PathBuf> {
    let path = std::path::PathBuf::from(raw);
    let file_name = path.file_name()?.to_str()?;
    let expected_prefix = if snapshot {
        format!("{}-pre-restore-", data_dir_name(data_dir))
    } else {
        format!("{}-restore-", data_dir_name(data_dir))
    };
    if !file_name.starts_with(&expected_prefix) {
        return None;
    }
    let parent = data_dir.parent()?;
    let canonical_parent = std::fs::canonicalize(parent).ok()?;
    let canonical_path_parent = std::fs::canonicalize(path.parent()?).ok()?;
    (canonical_parent == canonical_path_parent).then_some(path)
}

/// No-migrate open for restore probing (plaintext or encrypted).
fn probe_store(path: &std::path::Path, key: &str) -> CmdResult<hragents_store::Store> {
    if hragents_store::keyfile::is_plaintext_sqlite(path)? {
        Ok(hragents_store::Store::open_read_only(path)?)
    } else {
        Ok(hragents_store::Store::open_read_only_encrypted(path, key)?)
    }
}

/// True when the live database already is the fully installed restore:
/// its audit chain verifies against the live anchor under the supplied
/// key. A crash after install+anchor but before journal cleanup then
/// repairs as "completed" instead of rolling a good restore back.
/// Chunked byte comparison (database files exceed memory-comfortable
/// sizes at scale; metadata equality is checked first as a fast path).
fn files_byte_identical(a: &std::path::Path, b: &std::path::Path) -> bool {
    use std::io::Read;
    let (Ok(meta_a), Ok(meta_b)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    if meta_a.len() != meta_b.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let mut buf_a = [0u8; 65_536];
    let mut buf_b = [0u8; 65_536];
    loop {
        let (Ok(read_a), Ok(read_b)) = (fa.read(&mut buf_a), fb.read(&mut buf_b)) else {
            return false;
        };
        if read_a != read_b || buf_a[..read_a] != buf_b[..read_b] {
            return false;
        }
        if read_a == 0 {
            return true;
        }
    }
}

/// Streaming SHA-256 of a file (hex), for manifest verification.
fn sha256_file(path: &std::path::Path) -> Result<String, String> {
    use sha2::Digest;
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0u8; 65_536];
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hragents_core::audit::hex_sha256(&hasher.finalize()))
}

/// Every manifest member present in the live tree with a matching
/// SHA-256 — the proof an interrupted install actually landed whole.
fn manifest_matches_live_tree(data_dir: &std::path::Path, manifest: &serde_json::Value) -> bool {
    let Some(files) = manifest.get("files").and_then(|files| files.as_object()) else {
        return false;
    };
    !files.is_empty()
        && files.iter().all(|(name, hash)| {
            let Some(hash) = hash.as_str() else {
                return false;
            };
            let path = data_dir.join(name);
            path.is_file() && sha256_file(&path).is_ok_and(|actual| actual == hash)
        })
}

/// The manifest recorded in the restore journal for this snapshot
/// (written after extraction, before install). None when the crash
/// happened before extraction completed — then no keep is possible.
fn journal_manifest_for_snapshot(
    data_dir: &std::path::Path,
    snapshot: &std::path::Path,
) -> Option<serde_json::Value> {
    let snapshot_str = snapshot.display().to_string();
    find_restore_journals(data_dir)
        .into_iter()
        .find_map(|journal| {
            let raw = std::fs::read_to_string(&journal).ok()?;
            let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
            if value.get("snapshot")?.as_str()? != snapshot_str {
                return None;
            }
            value.get("manifest").cloned()
        })
}

fn restore_already_completed(
    data_dir: &std::path::Path,
    db_path: &std::path::Path,
    key: &str,
) -> bool {
    let Ok(store) = probe_store(db_path, key) else {
        return false;
    };
    if store.integrity_check().is_err() {
        return false;
    }
    let Ok((seq, head)) = store.audit_tail() else {
        return false;
    };
    hragents_store::audit_anchor::verify(data_dir, key, seq, head.as_deref(), |entry_seq| {
        store.audit_hash_at(entry_seq).ok().flatten()
    })
    .state
        == hragents_store::audit_anchor::AuditAnchorState::Ok
}

fn refuse_pending_rotation(data_dir: &std::path::Path) -> CmdResult<()> {
    if hragents_store::rotation::journal_path(data_dir).exists() {
        return Err(CommandError {
            code: "E_ROTATION_PENDING".into(),
            message: "an interrupted key rotation is pending; sign in (or recover with the recovery key) once so it can finish before restoring a backup"
                .into(),
        });
    }
    Ok(())
}

fn read_journal_field(journal: &std::path::Path, field: &str) -> Option<String> {
    let raw = std::fs::read_to_string(journal).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    value.get(field)?.as_str().map(str::to_owned)
}

fn install_restored_data(
    staging: &std::path::Path,
    data_dir: &std::path::Path,
) -> Result<(), String> {
    for name in [
        "hragents.db",
        "hragents.db-wal",
        "hragents.db-shm",
        "hragents.keys.json",
        "hragents.key",
    ] {
        let source = staging.join(name);
        if source.exists() {
            let destination = data_dir.join(name);
            std::fs::rename(&source, &destination)
                .map_err(|error| format!("install {name}: {error}"))?;
            hragents_store::security::protect_path(&destination)?;
        }
    }
    let source_docs = staging.join("documents");
    let dest_docs = data_dir.join("documents");
    if source_docs.exists() {
        if dest_docs.exists() {
            std::fs::remove_dir_all(&dest_docs)
                .map_err(|error| format!("replace documents: {error}"))?;
        }
        std::fs::rename(&source_docs, &dest_docs)
            .map_err(|error| format!("install documents: {error}"))?;
        hragents_store::security::protect_dir(&dest_docs)?;
    } else {
        hragents_store::security::protect_dir(&dest_docs)?;
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn restore_backup_set(
    state: State<'_, AppState>,
    archive: String,
    recovery_key: String,
) -> CmdResult<RestoreOutcome> {
    if state
        .service
        .lock()
        .map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?
        .is_some()
    {
        return Err(CommandError {
            code: "E_LOCKED_REQUIRED".into(),
            message: "lock the app before restoring a backup".into(),
        });
    }
    if !hragents_store::keyvault::is_valid_recovery_key(&recovery_key) {
        return Err(CommandError {
            code: "E_RECOVERY_KEY".into(),
            message: "the recovery key must be 64 hexadecimal characters".into(),
        });
    }
    let key = hragents_store::keyvault::normalize_recovery_key(&recovery_key);
    // A pending key rotation owns the live key generation; restoring under
    // it would strand the journal against a replaced database.
    refuse_pending_rotation(&state.data_dir)?;
    let archive = state.take_approved_path(&archive)?;
    if !archive.is_file() {
        return Err(CommandError {
            code: "E_ARCHIVE".into(),
            message: format!("backup archive not found: {}", archive.display()),
        });
    }
    let stamp = restore_stamp();
    let parent = state.data_dir.parent().unwrap_or(std::path::Path::new("."));
    let name = data_dir_name(&state.data_dir);
    let staging = parent.join(format!("{name}-restore-{stamp}"));
    let snapshot = parent.join(format!("{name}-pre-restore-{stamp}"));
    if staging.exists() || snapshot.exists() {
        return Err(CommandError {
            code: "E_RESTORE".into(),
            message: "restore staging/snapshot path already exists; refusing to reuse it".into(),
        });
    }
    // Journal the restore before moving anything: a crash after this point
    // leaves the journal behind so startup flags the interruption and repair
    // can roll the snapshot back.
    let journal = restore_journal_path(&state.data_dir, &stamp);
    write_file_synced(
        &journal,
        serde_json::json!({
            "version": 1,
            "staging": staging.display().to_string(),
            "snapshot": snapshot.display().to_string(),
            "started_stamp": stamp,
        })
        .to_string()
        .as_bytes(),
    )
    .map_err(|error| CommandError {
        code: "E_RESTORE".into(),
        message: format!("write restore journal: {error}"),
    })?;
    hragents_store::security::protect_path(&journal).map_err(|error| CommandError {
        code: "E_RESTORE".into(),
        message: error,
    })?;
    // Verify the archive and extract it beside the live data first.
    let manifest = hragents_ipc::backup_set::restore(&archive, &staging, Some(&key))?;
    // Record the manifest in the journal BEFORE installing: if the
    // install crashes after the live tree was replaced but before the
    // receipt/anchor landed, repair can verify the live tree against
    // this manifest and KEEP the restore (rebase + receipt + anchor)
    // instead of always rolling back.
    write_file_synced(
        &journal,
        serde_json::json!({
            "version": 1,
            "staging": staging.display().to_string(),
            "snapshot": snapshot.display().to_string(),
            "started_stamp": stamp,
            "manifest": manifest,
        })
        .to_string()
        .as_bytes(),
    )
    .map_err(|error| CommandError {
        code: "E_RESTORE".into(),
        message: format!("update restore journal with manifest: {error}"),
    })?;
    std::fs::create_dir_all(&snapshot).map_err(|error| CommandError {
        code: "E_RESTORE".into(),
        message: format!("create snapshot dir: {error}"),
    })?;
    hragents_store::security::protect_dir(&snapshot).map_err(|error| CommandError {
        code: "E_RESTORE".into(),
        message: format!("protect snapshot dir: {error}"),
    })?;
    // Snapshot by COPY, keys and documents first and the database last,
    // with the completion sentinel written after everything: a crash
    // mid-snapshot then leaves the live tree either untouched (before the
    // database copy) or covered by a sentinel-less snapshot that repair
    // refuses to roll back from, instead of stranding moved-away files.
    for name in ["hragents.key", "hragents.keys.json"] {
        let source = state.data_dir.join(name);
        if source.exists() {
            let destination = snapshot.join(name);
            copy_file_synced(&source, &destination).map_err(|error| CommandError {
                code: "E_RESTORE".into(),
                message: format!("snapshot {name}: {error}"),
            })?;
            hragents_store::security::protect_path(&destination).map_err(|error| CommandError {
                code: "E_RESTORE".into(),
                message: format!("protect snapshot {name}: {error}"),
            })?;
        }
    }
    let live_docs = state.data_dir.join("documents");
    if live_docs.exists() {
        let snapshot_docs = snapshot.join("documents");
        hragents_ipc::backup_set::copy_tree(&live_docs, &snapshot_docs).map_err(|error| {
            CommandError {
                code: "E_RESTORE".into(),
                message: format!("snapshot documents: {error}"),
            }
        })?;
        hragents_store::security::protect_dir(&snapshot_docs).map_err(|error| CommandError {
            code: "E_RESTORE".into(),
            message: format!("protect snapshot documents: {error}"),
        })?;
    }
    for name in ["hragents.db", "hragents.db-wal", "hragents.db-shm"] {
        let source = state.data_dir.join(name);
        if source.exists() {
            let destination = snapshot.join(name);
            copy_file_synced(&source, &destination).map_err(|error| CommandError {
                code: "E_RESTORE".into(),
                message: format!("snapshot {name}: {error}"),
            })?;
            hragents_store::security::protect_path(&destination).map_err(|error| CommandError {
                code: "E_RESTORE".into(),
                message: format!("protect snapshot {name}: {error}"),
            })?;
        }
    }
    write_file_synced(
        &snapshot.join(hragents_ipc::backup_set::SNAPSHOT_SENTINEL),
        b"complete\n",
    )
    .map_err(|error| CommandError {
        code: "E_RESTORE".into(),
        message: format!("write snapshot sentinel: {error}"),
    })?;
    if let Err(error) = install_restored_data(&staging, &state.data_dir) {
        // Roll back only from a sentinel-complete snapshot, by copying out
        // of it (the snapshot stays intact for a repair retry). Restoring
        // only db+keys left the restored WAL/SHM/key beside the old
        // database: a mixed install no binary could open — so every member
        // the forward install may have replaced is put back.
        let _ = std::fs::remove_dir_all(&staging);
        if !snapshot
            .join(hragents_ipc::backup_set::SNAPSHOT_SENTINEL)
            .is_file()
        {
            return Err(CommandError {
                code: "E_RESTORE".into(),
                message: format!(
                    "{error}; the pre-restore snapshot at {} is incomplete, so the live data was left untouched for manual recovery",
                    snapshot.display()
                ),
            });
        }
        for name in [
            "hragents.db",
            "hragents.db-wal",
            "hragents.db-shm",
            "hragents.keys.json",
            "hragents.key",
        ] {
            let saved = snapshot.join(name);
            if saved.exists() {
                let _ = std::fs::remove_file(state.data_dir.join(name));
                let _ = std::fs::copy(&saved, state.data_dir.join(name));
            }
        }
        let snapshot_docs = snapshot.join("documents");
        if snapshot_docs.exists() {
            let restored_docs = state.data_dir.join("documents");
            let _ = std::fs::remove_dir_all(&restored_docs);
            let _ = hragents_ipc::backup_set::copy_tree(&snapshot_docs, &restored_docs);
        }
        return Err(CommandError {
            code: "E_RESTORE".into(),
            message: format!(
                "{error}; the pre-restore snapshot was kept at {}",
                snapshot.display()
            ),
        });
    }
    let _ = std::fs::remove_dir_all(&staging);
    // Both anchors belong to the replaced chain. Remove both, write the
    // post-restore receipt, then anchor the restored head in both slots.
    hragents_store::audit_anchor::delete(&state.data_dir).map_err(|error| CommandError {
        code: "E_AUDIT_ANCHOR".into(),
        message: error,
    })?;
    let mut store = hragents_store::Store::open_encrypted(&state.db_path, &key)?;
    store.rebase_document_paths(&state.data_dir.join("documents"))?;
    store.append_audit(
        &hragents_core::audit::AuditActor::system("restore"),
        "backup.restored",
        "installation",
        &archive.display().to_string(),
        serde_json::json!({
            "snapshot": snapshot.display().to_string(),
            "audit_entries": manifest.audit_entries,
            "documents": manifest.documents,
        }),
        hragents_core::time::UtcInstant::now(),
    )?;
    let (seq, head) = store.audit_tail()?;
    if let Some(head) = head {
        hragents_store::audit_anchor::write(
            &state.data_dir,
            &key,
            seq,
            &head,
            hragents_core::time::UtcInstant::now().millis(),
        )
        .map_err(|error| CommandError {
            code: "E_AUDIT_ANCHOR".into(),
            message: error,
        })?;
    }
    let vault = hragents_store::keyvault::KeyVault::load(&state.data_dir)
        .ok()
        .flatten();
    state.set_company(
        vault
            .as_ref()
            .and_then(|vault| vault.company().map(str::to_owned)),
    );
    state.set_mode(if vault.is_some() {
        AppMode::Login
    } else if hragents_store::keyfile::key_path(&state.data_dir).exists() {
        AppMode::Legacy
    } else {
        AppMode::Recovery
    });
    if let Ok(mut locked) = state.locked.lock() {
        *locked = None;
    }
    // The restore completed and re-anchored: the journal has served its
    // purpose. A later crash leaves no journal, so startup will not flag it.
    let _ = std::fs::remove_file(&journal);
    if let Ok(mut flag) = state.restore_interrupted.lock() {
        *flag = None;
    }
    // The restored database is a different installation; a remembered key
    // belongs to the data it was created for.
    if let Err(error) = hragents_store::remember::clear(&state.data_dir) {
        hragents_core::logging::warn("session", &format!("clear stay-signed-in: {error}"));
    }
    Ok(RestoreOutcome {
        snapshot_path: snapshot.display().to_string(),
        audit_entries: manifest.audit_entries,
        documents: manifest.documents,
    })
}

#[tauri::command(rename_all = "snake_case")]
fn repair_interrupted_restore(
    state: State<'_, AppState>,
    recovery_key: String,
) -> CmdResult<Vec<String>> {
    if state
        .service
        .lock()
        .map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?
        .is_some()
    {
        return Err(CommandError {
            code: "E_LOCKED_REQUIRED".into(),
            message: "lock the app before repairing the interrupted restore".into(),
        });
    }
    if !hragents_store::keyvault::is_valid_recovery_key(&recovery_key) {
        return Err(CommandError {
            code: "E_RECOVERY_KEY".into(),
            message: "the recovery key must be 64 hexadecimal characters".into(),
        });
    }
    let snapshot = state
        .restore_interrupted
        .lock()
        .ok()
        .and_then(|guard| guard.clone())
        .map(std::path::PathBuf::from);
    let Some(snapshot) = snapshot else {
        return Err(CommandError {
            code: "E_RESTORE".into(),
            message: "no interrupted restore was recorded".into(),
        });
    };
    refuse_pending_rotation(&state.data_dir)?;
    // The snapshot path ultimately comes from unauthenticated journal JSON:
    // validate it is this install's sibling snapshot before touching it.
    let snapshot = validated_restore_sibling(&state.data_dir, &snapshot.to_string_lossy(), true)
        .ok_or(CommandError {
            code: "E_RESTORE".into(),
            message: "the recorded pre-restore snapshot path does not match this installation; refusing to act on it".into(),
        })?;
    let key = hragents_store::keyvault::normalize_recovery_key(&recovery_key);
    let cleanup_journals = |data_dir: &std::path::Path| {
        for journal in find_restore_journals(data_dir) {
            if let Some(staging) = read_journal_field(&journal, "staging")
                && let Some(staging) = validated_restore_sibling(data_dir, &staging, false)
            {
                let _ = std::fs::remove_dir_all(staging);
            }
            let _ = std::fs::remove_file(journal);
        }
    };
    if !snapshot.join("hragents.db").is_file() {
        if state.db_path.is_file() {
            // Journal-only leftover: the crash happened before anything moved.
            // Drop the staging area and the journal, then carry on.
            cleanup_journals(&state.data_dir);
            if let Ok(mut flag) = state.restore_interrupted.lock() {
                *flag = None;
            }
            return Ok(Vec::new());
        }
        return Err(CommandError {
            code: "E_RESTORE_INTERRUPTED".into(),
            message: format!(
                "the pre-restore snapshot at {} is incomplete and the live database is missing; recover manually from a backup archive",
                snapshot.display()
            ),
        });
    }
    // Byte-identical live/snapshot databases prove the install never
    // moved anything (crash before/at the snapshot, or a same-install
    // restore): no key knowledge is needed to converge — drop the
    // staging area and journal and keep the live tree. Without this, a
    // cross-key restore (backup from another install) wedges repair
    // forever: the supplied backup key opens neither the live DB nor
    // the snapshot, yet there is nothing to roll back.
    if state.db_path.is_file()
        && files_byte_identical(&snapshot.join("hragents.db"), &state.db_path)
    {
        cleanup_journals(&state.data_dir);
        if let Ok(mut flag) = state.restore_interrupted.lock() {
            *flag = None;
        }
        return Ok(Vec::new());
    }
    // A crash after the install and anchor write but before journal cleanup
    // means the restore actually completed: keep it (and keep the snapshot
    // as the previous install's recovery copy) instead of rolling back.
    if restore_already_completed(&state.data_dir, &state.db_path, &key) {
        cleanup_journals(&state.data_dir);
        if let Ok(mut flag) = state.restore_interrupted.lock() {
            *flag = None;
        }
        return Ok(Vec::new());
    }
    // Installed-but-unanchored window: the restore installed its data
    // and appended the backup.restored receipt, but crashed before the
    // anchor rewrite (both slots were already deleted). The receipt,
    // naming THIS snapshot, proves the install completed — re-anchor
    // the live tail and keep the restore instead of rolling a good
    // install back (a rollback here also used to strand the install
    // anchorless, since the snapshot never carried the anchor slots).
    if let Ok(store) = probe_store(&state.db_path, &key)
        && store.integrity_check().is_ok_and(|check| check == "ok")
        && store.verify_audit().is_ok()
        && let Ok(Some(payload)) = store.latest_audit_payload_for_action("backup.restored")
        && let Ok(receipt) = serde_json::from_str::<serde_json::Value>(&payload)
        && receipt
            .get("snapshot")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|recorded| {
                validated_restore_sibling(&state.data_dir, recorded, true).is_some()
            })
    {
        if let Ok((seq, Some(head))) = store.audit_tail() {
            hragents_store::audit_anchor::write(
                &state.data_dir,
                &key,
                seq,
                &head,
                hragents_core::time::UtcInstant::now().millis(),
            )
            .map_err(|error| CommandError {
                code: "E_AUDIT_ANCHOR".into(),
                message: error,
            })?;
        }
        drop(store);
        cleanup_journals(&state.data_dir);
        if let Ok(mut flag) = state.restore_interrupted.lock() {
            *flag = None;
        }
        return Ok(Vec::new());
    }
    // Receipt-less keep: the install replaced the live tree but crashed
    // before the receipt/anchor (or during rebase). The journal's
    // manifest is the proof standard: the live DB must open under the
    // supplied key with the manifest's schema + audit count, and EVERY
    // manifest member must hash-match the live tree. Only then finish
    // the install in place (rebase → receipt → anchor) instead of
    // rolling a complete restore back — the cross-key case where the
    // snapshot belongs to another key generation and cannot be probed.
    if let Some(manifest) = journal_manifest_for_snapshot(&state.data_dir, &snapshot)
        && manifest_matches_live_tree(&state.data_dir, &manifest)
        && let Ok(store) = probe_store(&state.db_path, &key)
        && store.integrity_check().is_ok_and(|check| check == "ok")
        && store.verify_audit().is_ok_and(|verification| {
            verification.entries as u64
                == manifest
                    .get("audit_entries")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(u64::MAX)
        })
        && store.schema_version().is_ok_and(|version| {
            version
                == manifest
                    .get("schema_version")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(i64::MIN)
        })
    {
        drop(store);
        let mut store = hragents_store::Store::open_encrypted(&state.db_path, &key)?;
        store.rebase_document_paths(&state.data_dir.join("documents"))?;
        store.append_audit(
            &hragents_core::audit::AuditActor::system("restore"),
            "backup.restored",
            "installation",
            &snapshot.display().to_string(),
            serde_json::json!({
                "snapshot": snapshot.display().to_string(),
                "audit_entries": manifest.get("audit_entries"),
                "documents": manifest.get("documents"),
                "repaired_without_receipt": true,
            }),
            hragents_core::time::UtcInstant::now(),
        )?;
        let (seq, head) = store.audit_tail()?;
        if let Some(head) = head {
            hragents_store::audit_anchor::write(
                &state.data_dir,
                &key,
                seq,
                &head,
                hragents_core::time::UtcInstant::now().millis(),
            )
            .map_err(|error| CommandError {
                code: "E_AUDIT_ANCHOR".into(),
                message: error,
            })?;
        }
        drop(store);
        cleanup_journals(&state.data_dir);
        if let Ok(mut flag) = state.restore_interrupted.lock() {
            *flag = None;
        }
        return Ok(Vec::new());
    }
    // The snapshot must open before rollback touches the live tree — a
    // wrong key must never trigger a rollback onto a database the
    // operator cannot open. Cross-key restores carry two generations:
    // the supplied key may belong to the BACKUP (live tree) while the
    // snapshot belongs to this install. Probe the snapshot with the
    // supplied key first, then with the snapshot's own legacy keyfile
    // (copied into the snapshot; unwraps with the current OS user).
    // Whichever opens the snapshot is also the re-anchor key below.
    let snapshot_db = snapshot.join("hragents.db");
    let snapshot_key = {
        let supplied_opens = probe_store(&snapshot_db, &key)
            .is_ok_and(|store| store.integrity_check().is_ok_and(|check| check == "ok"));
        if supplied_opens {
            Some(key.clone())
        } else {
            let snap_keyfile = snapshot.join("hragents.key");
            hragents_store::keyfile::read_key(&snap_keyfile)
                .ok()
                .filter(|candidate| {
                    probe_store(&snapshot_db, candidate)
                        .is_ok_and(|store| store.integrity_check().is_ok_and(|check| check == "ok"))
                })
        }
    };
    let Some(snapshot_key) = snapshot_key else {
        return Err(CommandError {
            code: "E_RECOVERY_KEY".into(),
            message: "the pre-restore snapshot does not open with the supplied recovery key or its legacy key file; supply this installation's recovery key to roll back (or the backup's key if the restore already installed); the live data was left untouched"
                .into(),
        });
    };
    let restored = hragents_ipc::backup_set::rollback_snapshot(&state.data_dir, &snapshot)?;
    // The failed restore deleted both anchor slots before crashing, and
    // the snapshot set never carried them: re-anchor the rolled-back
    // chain at its verified tail, or the login anchor gate stays
    // blocked on a healthy database. Before journal/snapshot cleanup so
    // a failure here leaves the repair retryable.
    {
        let live = probe_store(&state.db_path, &snapshot_key).map_err(|_| CommandError {
            code: "E_AUDIT_ANCHOR".into(),
            message:
                "rollback installed the snapshot but it does not reopen with the snapshot key; retry the repair"
                    .into(),
        })?;
        if let Ok((seq, Some(head))) = live.audit_tail() {
            hragents_store::audit_anchor::write(
                &state.data_dir,
                &snapshot_key,
                seq,
                &head,
                hragents_core::time::UtcInstant::now().millis(),
            )
            .map_err(|error| CommandError {
                code: "E_AUDIT_ANCHOR".into(),
                message: format!("re-anchor after rollback failed: {error}; retry the repair"),
            })?;
        }
    }
    cleanup_journals(&state.data_dir);
    let _ = std::fs::remove_dir_all(&snapshot);
    if let Ok(mut flag) = state.restore_interrupted.lock() {
        *flag = None;
    }
    Ok(restored)
}

#[tauri::command(rename_all = "snake_case")]
fn company_profile(state: State<'_, AppState>) -> CmdResult<CompanyProfileView> {
    with_service(&state, |service| service.company_profile())
}

#[tauri::command(rename_all = "snake_case")]
fn update_company(
    state: State<'_, AppState>,
    legal_name: String,
    npwp: Option<String>,
    address: Option<String>,
) -> CmdResult<CompanyProfileView> {
    with_service(&state, |service| {
        service.update_company(&legal_name, npwp.as_deref(), address.as_deref())
    })
}

#[tauri::command(rename_all = "snake_case")]
fn import_employees_csv(state: State<'_, AppState>, csv: String) -> CmdResult<EmployeeCsvOutcome> {
    with_service(&state, |service| service.import_employees_csv(&csv))
}

#[tauri::command(rename_all = "snake_case")]
fn restart_app(app: AppHandle) {
    app.restart();
}

#[tauri::command(rename_all = "snake_case")]
fn app_info(app: AppHandle, state: State<'_, AppState>) -> CmdResult<AppInfo> {
    Ok(AppInfo {
        name: "HRAgents",
        // The bundle version can be overridden by the release build, so read
        // the running package instead of the compiled-in crate version. This
        // keeps Settings → Updates and latest.json in agreement on the channel.
        version: app.package_info().version.to_string(),
        company: state.company(),
        setup_required: state.mode() == AppMode::Setup,
        role: state
            .handle()
            .with_service_sync_no_touch(|service| {
                Ok(service
                    .current_session()
                    .ok()
                    .and_then(|session| {
                        if session.locked {
                            None
                        } else {
                            Some(session.role)
                        }
                    })
                    .map(|role| role.as_str().to_owned()))
            })
            .ok()
            .flatten(),
        recovery_required: state.mode() == AppMode::Recovery,
        restore_interrupted: state
            .restore_interrupted
            .lock()
            .ok()
            .and_then(|guard| guard.clone()),
    })
}

fn vault_operator(
    service: &AppService,
    username: &str,
) -> CmdResult<hragents_store::keyvault::VaultOperator> {
    let operator = service
        .store()
        .operator_by_username(username)?
        .ok_or(CommandError {
            code: "E_OPERATOR".into(),
            message: "operator not found".into(),
        })?;
    Ok(hragents_store::keyvault::VaultOperator {
        operator_id: operator.id.to_string(),
        username: operator.username,
        display_name: operator.display_name,
    })
}

fn install_vault(
    state: &AppState,
    service: &mut AppService,
    username: &str,
    password: &str,
    db_key: &str,
    company: Option<&str>,
) -> CmdResult<()> {
    let operator = vault_operator(service, username)?;
    hragents_store::keyvault::KeyVault::create(
        &state.data_dir,
        company,
        operator,
        password,
        Some(db_key),
        hragents_store::keyvault::KdfParams::default(),
    )?;
    let _ = hragents_store::keyfile::retire(&hragents_store::keyfile::key_path(&state.data_dir));
    service.record_security_event(
        "security.key_vault_created",
        serde_json::json!({"format": hragents_store::keyvault::KEYS_FORMAT}),
    )?;
    Ok(())
}

/// Outcome of reconciling a pending rotation journal during recovery.
struct RecoveryRotation {
    active_key: String,
    journal_pending: bool,
    needs_quarantine: bool,
}

/// Reconcile an interrupted rotation for a recovery-key flow. The supplied
/// key must match one of the journal's key generations — while a journal
/// is pending it must never become authority merely by being well-formed.
/// A damaged journal (or a resume failure) is marked for quarantine: the
/// caller proceeds with the supplied key and quarantines only after that
/// key has proven itself by opening the database and rebuilding the vault.
fn recovery_rotation(state: &AppState, supplied_key: &str) -> CmdResult<RecoveryRotation> {
    let mut journal_pending = false;
    if let Ok(Some(journal)) = hragents_store::rotation::pending_journal(&state.data_dir) {
        journal_pending = true;
        if supplied_key != journal.old_key && supplied_key != journal.new_key {
            return Err(CommandError {
                code: "E_RECOVERY_KEY".into(),
                message: "the supplied key does not match either key generation of the interrupted key rotation".into(),
            });
        }
    }
    match hragents_store::rotation::resume(&state.data_dir, &state.db_path) {
        Ok(Some(active_key)) => Ok(RecoveryRotation {
            active_key,
            journal_pending: true,
            needs_quarantine: false,
        }),
        Ok(None) => Ok(RecoveryRotation {
            active_key: supplied_key.to_owned(),
            journal_pending,
            needs_quarantine: false,
        }),
        Err(_) => Ok(RecoveryRotation {
            active_key: supplied_key.to_owned(),
            journal_pending,
            needs_quarantine: true,
        }),
    }
}

/// Second phase of a recovery-time rotation reconcile, called only after
/// key custody has moved (vault rebuilt under the active key).
fn finish_recovery_rotation(
    state: &AppState,
    rotation: &RecoveryRotation,
    service: &mut AppService,
) -> CmdResult<()> {
    if rotation.needs_quarantine {
        hragents_store::rotation::quarantine_journal(&state.data_dir)?;
        service.record_security_event(
            "security.rotation_journal_quarantined",
            serde_json::json!({}),
        )?;
    } else if rotation.journal_pending {
        hragents_store::rotation::finish(&state.data_dir)?;
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn recover_with_key(
    state: State<'_, AppState>,
    key: String,
    username: String,
    password: String,
) -> CmdResult<SessionView> {
    if state.mode() == AppMode::Unlocked {
        return Err(CommandError {
            code: "E_ALREADY_OPEN".into(),
            message: "the database is already open".into(),
        });
    }
    if !hragents_store::keyvault::is_valid_recovery_key(&key) {
        return Err(CommandError {
            code: "E_RECOVERY_KEY".into(),
            message: "the recovery key must be 64 hexadecimal characters".into(),
        });
    }
    let key = hragents_store::keyvault::normalize_recovery_key(&key);
    let rotation = recovery_rotation(&state, &key)?;
    let key = rotation.active_key.clone();
    let mut service = AppService::open_encrypted(&state.db_path, &key)?;
    if rotation.journal_pending || rotation.needs_quarantine {
        // Rotation deletes the anchor slots before the new head is written;
        // re-establish from the intact chain under the active key before
        // login verification reaches the anchor gate.
        service.force_refresh_audit_anchor()?;
    }
    state.remember_database_key(&key);
    // The recovery key is the authority. The password field is the new local
    // password: the operator may have forgotten the old one entirely.
    // A remembered key from the previous vault must not survive recovery.
    if let Err(error) = hragents_store::remember::clear(&state.data_dir) {
        hragents_core::logging::warn("session", &format!("clear stay-signed-in: {error}"));
    }
    let operator = service
        .store()
        .operator_by_username(username.trim())?
        .ok_or(CommandError {
            code: "E_OPERATOR".into(),
            message: "no operator with that username exists in this database".into(),
        })?;
    let username = operator.username;
    service.login_verified(&username)?;
    service.reset_password_for_recovery(&username, &password)?;
    let company = service.company_name()?;
    let operator = vault_operator(&service, &username)?;
    // Fresh reauth stamp (recovery just proved/set this password) so
    // the stranded-operator cleanup below can use guarded mutations.
    let _ = service.reauth(&password);
    let recovered_operator_id = operator.operator_id.clone();
    hragents_store::keyvault::KeyVault::rebuild(
        &state.data_dir,
        company.as_deref(),
        operator,
        &password,
        &key,
        hragents_store::keyvault::KdfParams::default(),
    )?;
    // The rebuild discarded every other operator's wrap: those accounts
    // can never sign in again, yet would stay "active" in the database
    // — burning seat-cap slots and phantom-binding checker rules.
    // Deactivate them in the same recovery; a guard refusal is logged,
    // never allowed to fail the recovery itself.
    let recovered_id: hragents_core::ids::OperatorId = parse_id(&recovered_operator_id)?;
    let stranded: Vec<hragents_core::ids::OperatorId> = service
        .store()
        .list_operators()?
        .into_iter()
        .filter(|candidate| candidate.id != recovered_id && candidate.active)
        .map(|candidate| candidate.id)
        .collect();
    for stranded_id in stranded {
        if let Err(error) = service.set_operator_active(stranded_id, false) {
            hragents_core::logging::warn(
                "session",
                &format!(
                    "recovery cleanup: could not deactivate stranded operator {stranded_id}: {error:?}"
                ),
            );
        }
    }
    let _ = hragents_store::keyfile::retire(&hragents_store::keyfile::key_path(&state.data_dir));
    finish_recovery_rotation(&state, &rotation, &mut service)?;
    service.record_recovery_event()?;
    let session = service.current_session()?;
    state.set_company(company);
    if let Ok(mut locked) = state.locked.lock() {
        *locked = None;
    }
    {
        // Install the service and publish Unlocked mode in one critical
        // section: lock_now takes the service lock first, so it can
        // never interleave between the two and leave a live service
        // running under the Login gate (idle guard requires Unlocked).
        let mut guard = state.service.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?;
        *guard = Some(service);
        state.set_mode(AppMode::Unlocked);
    }
    spawn_auto_backup(&state);
    Ok(session)
}

#[tauri::command(rename_all = "snake_case")]
fn recover_enroll_operator(
    state: State<'_, AppState>,
    key: String,
    username: String,
    display_name: String,
    password: String,
) -> CmdResult<SessionView> {
    if state.mode() == AppMode::Unlocked {
        return Err(CommandError {
            code: "E_ALREADY_OPEN".into(),
            message: "the database is already open".into(),
        });
    }
    if !hragents_store::keyvault::is_valid_recovery_key(&key) {
        return Err(CommandError {
            code: "E_RECOVERY_KEY".into(),
            message: "the recovery key must be 64 hexadecimal characters".into(),
        });
    }
    let key = hragents_store::keyvault::normalize_recovery_key(&key);
    let rotation = recovery_rotation(&state, &key)?;
    let key = rotation.active_key.clone();
    let mut service = AppService::open_encrypted(&state.db_path, &key)?;
    if rotation.journal_pending || rotation.needs_quarantine {
        service.force_refresh_audit_anchor()?;
    }
    state.remember_database_key(&key);
    let session = service.enroll_operator_after_recovery(&username, &display_name, &password)?;
    let company = service.company_name()?;
    let operator = vault_operator(&service, &username.trim().to_lowercase())?;
    // Fresh reauth stamp (recovery just proved/set this password) so
    // the stranded-operator cleanup below can use guarded mutations.
    let _ = service.reauth(&password);
    let recovered_operator_id = operator.operator_id.clone();
    hragents_store::keyvault::KeyVault::rebuild(
        &state.data_dir,
        company.as_deref(),
        operator,
        &password,
        &key,
        hragents_store::keyvault::KdfParams::default(),
    )?;
    // The rebuild discarded every other operator's wrap: those accounts
    // can never sign in again, yet would stay "active" in the database
    // — burning seat-cap slots and phantom-binding checker rules.
    // Deactivate them in the same recovery; a guard refusal is logged,
    // never allowed to fail the recovery itself.
    let recovered_id: hragents_core::ids::OperatorId = parse_id(&recovered_operator_id)?;
    let stranded: Vec<hragents_core::ids::OperatorId> = service
        .store()
        .list_operators()?
        .into_iter()
        .filter(|candidate| candidate.id != recovered_id && candidate.active)
        .map(|candidate| candidate.id)
        .collect();
    for stranded_id in stranded {
        if let Err(error) = service.set_operator_active(stranded_id, false) {
            hragents_core::logging::warn(
                "session",
                &format!(
                    "recovery cleanup: could not deactivate stranded operator {stranded_id}: {error:?}"
                ),
            );
        }
    }
    let _ = hragents_store::keyfile::retire(&hragents_store::keyfile::key_path(&state.data_dir));
    finish_recovery_rotation(&state, &rotation, &mut service)?;
    service.record_recovery_event()?;
    service.refresh_audit_anchor()?;
    state.set_company(company);
    if let Ok(mut locked) = state.locked.lock() {
        *locked = None;
    }
    {
        // Install the service and publish Unlocked mode in one critical
        // section: lock_now takes the service lock first, so it can
        // never interleave between the two and leave a live service
        // running under the Login gate (idle guard requires Unlocked).
        let mut guard = state.service.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?;
        *guard = Some(service);
        state.set_mode(AppMode::Unlocked);
    }
    spawn_auto_backup(&state);
    Ok(session)
}

#[tauri::command(rename_all = "snake_case")]
fn setup_first_run(state: State<'_, AppState>, input: SetupInput) -> CmdResult<SessionView> {
    if state.mode() != AppMode::Setup {
        return Err(CommandError {
            code: "E_ALREADY_SETUP".into(),
            message: "this installation already has a key vault".into(),
        });
    }
    // Validate before the first database/key file is created. A failure after
    // that point can leave an installation in Legacy mode with no operator.
    if input.company_name.trim().chars().count() < 2 {
        return Err(CommandError {
            code: "E_COMPANY_NAME".into(),
            message: "company name needs at least two characters".into(),
        });
    }
    if input.operator_name.trim().chars().count() < 2 {
        return Err(CommandError {
            code: "E_OPERATOR_NAME".into(),
            message: "operator name needs at least two characters".into(),
        });
    }
    if input.username.trim().chars().count() < 2 {
        return Err(CommandError {
            code: "E_OPERATOR_USERNAME".into(),
            message: "username needs at least two characters".into(),
        });
    }
    if input.password.chars().count() < 12 {
        return Err(CommandError {
            code: "E_PASSWORD".into(),
            message: "password needs at least twelve characters".into(),
        });
    }
    let username = input.username.trim().to_lowercase();
    let password = input.password.clone();
    let company = input.company_name.trim().to_owned();
    // Interrupted-setup recovery: when startup detected an existing
    // operator-less database encrypted under the keyfile key, reuse
    // that key — generating a fresh one would orphan the database.
    // (service.setup_first_run re-checks that no operator exists.)
    let reused_key = if state.db_path.exists() {
        hragents_store::keyfile::unlock_key_for(&state.data_dir, &state.db_path)
            .ok()
            .filter(|key| hragents_store::keyfile::is_valid_key(key))
    } else {
        None
    };
    let db_key = match reused_key {
        Some(key) => key,
        None => {
            let key = hragents_store::keyvault::generate_key()?;
            // Keep a legacy fallback until the vault is committed. It is removed before
            // the command returns, so the steady state has no auto-unlock file.
            hragents_store::keyfile::write_key(&state.data_dir, &key)?;
            key
        }
    };
    let mut service = AppService::open_encrypted(&state.db_path, &db_key)?;
    state.remember_database_key(&db_key);
    let session = service.setup_first_run(input)?;
    install_vault(
        &state,
        &mut service,
        &username,
        &password,
        &db_key,
        Some(&company),
    )?;
    state.set_company(Some(company));
    {
        // Install the service and publish Unlocked mode in one critical
        // section: lock_now takes the service lock first, so it can
        // never interleave between the two and leave a live service
        // running under the Login gate (idle guard requires Unlocked).
        let mut guard = state.service.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?;
        *guard = Some(service);
        state.set_mode(AppMode::Unlocked);
    }
    spawn_auto_backup(&state);
    Ok(session)
}

#[tauri::command(rename_all = "snake_case")]
fn login(state: State<'_, AppState>, username: String, password: String) -> CmdResult<SessionView> {
    if let Ok(flag) = state.restore_interrupted.lock()
        && let Some(snapshot) = flag.as_ref()
    {
        return Err(CommandError {
            code: "E_RESTORE_INTERRUPTED".into(),
            message: format!(
                "a backup restore was interrupted; the pre-restore snapshot was kept at {snapshot}; run repair_interrupted_restore with your recovery key, then sign in"
            ),
        });
    }
    if state.mode() == AppMode::Unlocked {
        let still_active = state
            .service
            .lock()
            .map_err(|_| CommandError {
                code: "E_STATE".into(),
                message: "state is poisoned".into(),
            })?
            .as_ref()
            .and_then(|service| service.current_session().ok())
            .is_some();
        if still_active {
            return Err(CommandError {
                code: "E_ALREADY_OPEN".into(),
                message: "the database is already open".into(),
            });
        }
        *state.service.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })? = None;
        state.set_mode(AppMode::Login);
    }
    let mode = state.mode();
    let service = match mode {
        AppMode::Legacy => {
            // Converts a legacy plaintext database in place and returns the
            // DPAPI-wrapped install key. It is removed once the vault is written.
            let key = hragents_ipc::unlock_encrypted_database(&state.data_dir, &state.db_path)?;
            let mut service = AppService::open_encrypted(&state.db_path, &key)?;
            state.remember_database_key(&key);
            service.login(&username, &password)?;
            let company = service.company_name()?;
            let username = username.trim().to_lowercase();
            install_vault(
                &state,
                &mut service,
                &username,
                &password,
                &key,
                company.as_deref(),
            )?;
            state.set_company(company);
            service
        }
        AppMode::Login | AppMode::Locked => {
            let mut vault =
                hragents_store::keyvault::KeyVault::load(&state.data_dir)?.ok_or(CommandError {
                    code: "E_VAULT".into(),
                    message: "the key vault is missing; recover with the 64-hex key".into(),
                })?;
            let unlocked = vault.unlock(&username, &password)?;
            // A crash after a database rekey but before the vault was rewrapped
            // is recoverable from the sealed rotation journal. Resume completes
            // the data rekey only; the vault is rewrapped to the active key
            // first, and only then does the journal finish.
            let resumed = hragents_store::rotation::resume(&state.data_dir, &state.db_path)?;
            let active_key = resumed.clone().unwrap_or_else(|| unlocked.db_key.clone());
            if active_key != unlocked.db_key {
                vault.set_db_key(&active_key, &unlocked.username, &password)?;
                let _ = hragents_store::keyfile::retire(&hragents_store::keyfile::key_path(
                    &state.data_dir,
                ));
            }
            let mut service = AppService::open_encrypted(&state.db_path, &active_key)?;
            if resumed.is_some() {
                // Rotation deleted the anchor slots; re-establish under the
                // new key from the intact chain BEFORE finishing the
                // journal — a crash between journal deletion and anchor
                // write would leave neither and brick the next login.
                service.force_refresh_audit_anchor()?;
                hragents_store::rotation::finish(&state.data_dir)?;
            }
            state.remember_database_key(&active_key);
            service.login_verified(&unlocked.username)?;
            state.set_company(
                vault
                    .company()
                    .map(str::to_owned)
                    .or(service.company_name()?),
            );
            service
        }
        AppMode::Setup => {
            return Err(CommandError {
                code: "E_SETUP".into(),
                message: "create the installation before signing in".into(),
            });
        }
        AppMode::Recovery => {
            return Err(CommandError {
                code: "E_RECOVERY_REQUIRED".into(),
                message: "recover the installation with the 64-hex key".into(),
            });
        }
        AppMode::Unlocked => {
            return Err(CommandError {
                code: "E_ALREADY_OPEN".into(),
                message: "the database is already open".into(),
            });
        }
    };
    let session = service.current_session()?;
    if state.locked_session().is_some()
        && let Ok(mut locked) = state.locked.lock()
    {
        *locked = None;
    }
    {
        // Install the service and publish Unlocked mode in one critical
        // section: lock_now takes the service lock first, so it can
        // never interleave between the two and leave a live service
        // running under the Login gate (idle guard requires Unlocked).
        let mut guard = state.service.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?;
        *guard = Some(service);
        state.set_mode(AppMode::Unlocked);
    }
    spawn_auto_backup(&state);
    Ok(session)
}

#[derive(Debug, Serialize)]
struct StaySignedInStatus {
    enabled: bool,
    expires_at_ms: Option<i64>,
    window_days: i64,
}

fn stay_signed_in_status(data_dir: &std::path::Path) -> StaySignedInStatus {
    let now = hragents_core::time::UtcInstant::now().millis();
    match hragents_store::remember::load(data_dir, now) {
        Ok(Some(record)) => StaySignedInStatus {
            enabled: true,
            expires_at_ms: Some(record.expires_at_ms),
            window_days: hragents_store::remember::WINDOW_DAYS,
        },
        _ => StaySignedInStatus {
            enabled: false,
            expires_at_ms: None,
            window_days: hragents_store::remember::WINDOW_DAYS,
        },
    }
}

/// Opt-in 90-day passwordless start on this Windows account. The password is
/// required to enable it, the record is DPAPI-sealed to this user, and it is
/// deleted by sign-out, key rotation, restore, recovery, or expiry.
#[tauri::command(rename_all = "snake_case")]
fn set_stay_signed_in(
    state: State<'_, AppState>,
    enabled: bool,
    password: String,
) -> CmdResult<StaySignedInStatus> {
    let now = hragents_core::time::UtcInstant::now().millis();
    if enabled {
        let (username, key) = with_service(&state, |service| {
            service.reauth(&password)?;
            let username = service.session_username().unwrap_or_default().to_owned();
            let key = service
                .database_key()
                .ok_or_else(|| {
                    hragents_ipc::AppError::Domain(hragents_core::error::DomainError::validation(
                        "E_KEY",
                        "the database key is unavailable; unlock again before enabling",
                    ))
                })?
                .to_owned();
            service.record_security_event(
                "security.stay_signed_in_enabled",
                serde_json::json!({
                    "window_days": hragents_store::remember::WINDOW_DAYS,
                    "expires_at_ms": hragents_store::remember::window_end_ms(now),
                }),
            )?;
            Ok((username, key))
        })?;
        hragents_store::remember::save(
            &state.data_dir,
            &username,
            &key,
            hragents_store::remember::window_end_ms(now),
        )?;
    } else {
        with_service(&state, |service| {
            service.reauth(&password)?;
            service.record_security_event("security.stay_signed_in_disabled", serde_json::json!({}))
        })?;
        hragents_store::remember::clear(&state.data_dir)?;
    }
    Ok(stay_signed_in_status(&state.data_dir))
}

#[tauri::command(rename_all = "snake_case")]
fn stay_signed_in(state: State<'_, AppState>) -> CmdResult<StaySignedInStatus> {
    Ok(stay_signed_in_status(&state.data_dir))
}

/// Reopen a remembered installation without a password. Called once at startup
/// for the normal login mode only; any failure clears the record and leaves the
/// password gate in place.
fn try_remembered_sign_in(state: &AppState) {
    if state.mode() != AppMode::Login
        || state
            .restore_interrupted
            .lock()
            .ok()
            .is_some_and(|guard| guard.is_some())
    {
        return;
    }
    let now_ms = hragents_core::time::UtcInstant::now().millis();
    let record = match hragents_store::remember::load(&state.data_dir, now_ms) {
        Ok(Some(record)) => record,
        Ok(None) => return,
        Err(error) => {
            hragents_core::logging::warn("session", &format!("stay-signed-in unreadable: {error}"));
            return;
        }
    };
    let opened = (|| -> Result<AppService, AppError> {
        let mut service = AppService::open_encrypted(&state.db_path, &record.db_key)?;
        let remaining = ((record.expires_at_ms - now_ms) / 1000).max(60);
        service.set_session_absolute_timeout_seconds(remaining);
        service.login_verified(&record.username)?;
        Ok(service)
    })();
    match opened {
        Ok(service) => {
            state.remember_database_key(&record.db_key);
            if let Ok(company) = service.company_name() {
                state.set_company(company);
            }
            match state.service.lock() {
                Ok(mut guard) => *guard = Some(service),
                Err(_) => {
                    let _ = hragents_store::remember::clear(&state.data_dir);
                    return;
                }
            }
            state.set_mode(AppMode::Unlocked);
            let _ = state.with_service_sync(|service| {
                service.record_security_event(
                    "security.auto_sign_in",
                    serde_json::json!({
                        "method": "remembered_record",
                        "expires_at_ms": record.expires_at_ms,
                    }),
                )
            });
            spawn_auto_backup(state);
            hragents_core::logging::info(
                "session",
                "opened the installation from the stay-signed-in record",
            );
        }
        Err(error) => {
            hragents_core::logging::warn(
                "session",
                &format!("remembered sign-in failed, clearing record: {error}"),
            );
            let _ = hragents_store::remember::clear(&state.data_dir);
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
fn logout(state: State<'_, AppState>) -> CmdResult<()> {
    if let Ok(mut portal) = state.portal.lock() {
        portal.stop();
    }
    let mut guard = state.service.lock().map_err(|_| CommandError {
        code: "E_STATE".into(),
        message: "state is poisoned".into(),
    })?;
    if let Some(service) = guard.as_mut() {
        service.logout()?;
    }
    *guard = None;
    if let Ok(mut locked) = state.locked.lock() {
        *locked = None;
    }
    if let Ok(mut key) = state.database_key.lock() {
        *key = None;
    }
    if let Ok(mut store) = state.read_store.lock() {
        *store = None;
    }
    if let Ok(mut operations) = state.operations.lock() {
        operations.clear();
    }
    state.clear_session_transients();
    // Signing out is an explicit "do not open this install without me": the
    // stay-signed-in record goes with it. Locking does not, so a relaunch
    // stays passwordless while the operator is still on shift.
    if let Err(error) = hragents_store::remember::clear(&state.data_dir) {
        hragents_core::logging::warn("session", &format!("clear stay-signed-in: {error}"));
    }
    state.set_mode(
        if hragents_store::keyvault::KeyVault::exists(&state.data_dir) {
            AppMode::Login
        } else if state.db_path.exists() {
            AppMode::Recovery
        } else {
            AppMode::Setup
        },
    );
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn lock(state: State<'_, AppState>) -> CmdResult<()> {
    state.lock_now("manual").map_err(|message| CommandError {
        code: "E_LOCK".into(),
        message,
    })
}

#[tauri::command(rename_all = "snake_case")]
fn unlock(state: State<'_, AppState>, password: String) -> CmdResult<SessionView> {
    if state.mode() != AppMode::Locked {
        return Err(CommandError {
            code: "E_NOT_LOCKED".into(),
            message: "the app is not locked".into(),
        });
    }
    // Peek, do not take: the slot is cleared only after a fully
    // successful unlock below. Taking it up front meant any later
    // failure (rotation resume, open, anchor refresh) stranded the
    // app in Locked mode with no session to resume — a typo-shaped
    // failure mode for infrastructure errors.
    let locked = state
        .locked
        .lock()
        .map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?
        .clone()
        .ok_or(CommandError {
            code: "E_LOCKED".into(),
            message: "no locked session to resume".into(),
        })?;
    let mut vault =
        hragents_store::keyvault::KeyVault::load(&state.data_dir)?.ok_or(CommandError {
            code: "E_VAULT".into(),
            message: "the key vault is missing; recover with the 64-hex key".into(),
        })?;
    // The locked session stays in its slot until success (peek above),
    // so a typo — or any failure below — leaves the lock screen intact.
    let unlocked = vault.unlock(&locked.username, &password)?;
    let resumed = hragents_store::rotation::resume(&state.data_dir, &state.db_path)?;
    let active_key = resumed.clone().unwrap_or_else(|| unlocked.db_key.clone());
    if active_key != unlocked.db_key {
        vault.set_db_key(&active_key, &unlocked.username, &password)?;
        let _ =
            hragents_store::keyfile::retire(&hragents_store::keyfile::key_path(&state.data_dir));
    }
    if resumed.is_some() {
        hragents_store::rotation::finish(&state.data_dir)?;
    }
    let mut service = AppService::open_encrypted(&state.db_path, &active_key)?;
    if resumed.is_some() {
        service.force_refresh_audit_anchor()?;
    }
    state.remember_database_key(&active_key);
    let session = service.restore_session(&unlocked.username, locked.session.started_at)?;
    {
        // Install the service and publish Unlocked mode in one critical
        // section: lock_now takes the service lock first, so it can
        // never interleave between the two and leave a live service
        // running under the Login gate (idle guard requires Unlocked).
        let mut guard = state.service.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?;
        *guard = Some(service);
        state.set_mode(AppMode::Unlocked);
    }
    // Success: the peeked locked session is consumed now.
    if let Ok(mut guard) = state.locked.lock() {
        *guard = None;
    }
    spawn_auto_backup(&state);
    Ok(session)
}

#[tauri::command(rename_all = "snake_case")]
fn reauth(state: State<'_, AppState>, password: String) -> CmdResult<SessionView> {
    with_service(&state, |service| service.reauth(&password))
}

#[tauri::command(rename_all = "snake_case")]
fn recovery_key(state: State<'_, AppState>, password: String) -> CmdResult<String> {
    with_service(&state, |service| service.recovery_key(&password))
}

#[tauri::command(rename_all = "snake_case")]
fn rotate_database_key(state: State<'_, AppState>, password: String) -> CmdResult<String> {
    let (new_key, username) = with_service(&state, |service| {
        let key = service.rotate_database_key(&password)?;
        let username = service.session_username().unwrap_or_default().to_owned();
        Ok((key, username))
    })?;
    let mut vault =
        hragents_store::keyvault::KeyVault::load(&state.data_dir)?.ok_or(CommandError {
            code: "E_VAULT".into(),
            message: "the key vault is missing".into(),
        })?;
    vault.set_db_key(&new_key, &username, &password)?;
    state.remember_database_key(&new_key);
    // Rotation changes the database key; a remembered record still holding the
    // old one would fail to open and be cleared on the next launch. Rewrite it
    // in place so the operator keeps the window they opted into.
    let now_ms = hragents_core::time::UtcInstant::now().millis();
    if let Ok(Some(record)) = hragents_store::remember::load(&state.data_dir, now_ms) {
        hragents_store::remember::save(
            &state.data_dir,
            &record.username,
            &new_key,
            record.expires_at_ms,
        )?;
    }
    // Custody has moved (vault + remembered record hold the new key):
    // only now may the rotation journal and pre-rotation backup go. If
    // any step above failed, the journal remains and the next login
    // resumes/reconciles instead of bricking the install.
    with_service(&state, |service| service.finish_key_rotation())?;
    Ok(new_key)
}

#[tauri::command(rename_all = "snake_case")]
fn change_password(
    state: State<'_, AppState>,
    current_password: String,
    new_password: String,
) -> CmdResult<()> {
    let username = with_service(&state, |service| {
        Ok(service.session_username().unwrap_or_default().to_owned())
    })?;
    // Dual-wrap convergence (crash-safe at every step): first add the
    // new password's vault wrap NEXT TO the old one, then change the
    // database credential, then drop the old wrap. A crash after any
    // step leaves a state a retry with the same (current, new) pair
    // converges from — both passwords unlock the vault during the
    // transition, and the DB-side reauth branch below accepts whichever
    // password the database currently holds. (The previous DB-first
    // order split-brained permanently on a mid-change kill: DB=new,
    // vault=old, and neither login path could recover.)
    let mut vault =
        hragents_store::keyvault::KeyVault::load(&state.data_dir)?.ok_or(CommandError {
            code: "E_VAULT".into(),
            message: "the key vault is missing".into(),
        })?;
    vault
        .begin_password_change(&username, &current_password, &new_password)
        .map_err(|error| CommandError {
            code: "E_VAULT".into(),
            message: format!(
                "the vault could not prepare the password change ({error}); no credentials were changed"
            ),
        })?;
    with_service(&state, |service| {
        if service.reauth(&current_password).is_ok() {
            service.update_operator_password(&new_password)?;
        } else {
            service.reauth(&new_password)?;
            service.update_operator_password(&new_password)?;
        }
        Ok(())
    })?;
    let mut vault =
        hragents_store::keyvault::KeyVault::load(&state.data_dir)?.ok_or(CommandError {
            code: "E_VAULT".into(),
            message: "the key vault is missing".into(),
        })?;
    vault
        .finish_password_change(&username, &new_password)
        .map_err(|error| CommandError {
            code: "E_VAULT".into(),
            message: format!(
                "database password changed but the vault cleanup failed ({error}); retry Change password with the same current and new passwords to converge, or use the recovery key"
            ),
        })
}

#[tauri::command(rename_all = "snake_case")]
fn current_session(state: State<'_, AppState>) -> CmdResult<SessionView> {
    if let Some(view) = state.locked_session() {
        return Ok(view);
    }
    let mut guard = state.service.lock().map_err(|_| CommandError {
        code: "E_STATE".into(),
        message: "state is poisoned".into(),
    })?;
    let Some(service) = guard.as_mut() else {
        return Err(CommandError {
            code: "E_UNAUTHENTICATED".into(),
            message: "sign in to open the database".into(),
        });
    };
    match service.current_session() {
        Ok(view) => Ok(view),
        Err(error) => {
            if error.code() == "E_UNAUTHENTICATED" {
                *guard = None;
                state.set_mode(AppMode::Login);
            }
            Err(error.into())
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
fn today(state: State<'_, AppState>) -> CmdResult<TodayView> {
    with_service(&state, |service| service.today())
}

#[tauri::command(rename_all = "snake_case")]
fn create_employee(state: State<'_, AppState>, input: CreateEmployeeInput) -> CmdResult<Employee> {
    with_service(&state, |service| service.create_employee(input))
}

#[tauri::command(rename_all = "snake_case")]
fn update_employee(
    state: State<'_, AppState>,
    employee_id: String,
    input: UpdateEmployeeInput,
) -> CmdResult<Employee> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| {
        service.update_employee(employee_id, input)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn list_employees_page(
    state: State<'_, AppState>,
    limit: usize,
    offset: usize,
) -> CmdResult<hragents_ipc::Page<Employee>> {
    with_service(&state, |service| service.list_employees_page(limit, offset))
}

#[tauri::command(rename_all = "snake_case")]
fn start_onboarding(
    state: State<'_, AppState>,
    employee_id: String,
    template: Option<String>,
) -> CmdResult<OnboardingPlan> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| {
        service.start_onboarding(employee_id, template.as_deref())
    })
}

#[tauri::command(rename_all = "snake_case")]
fn onboarding_for(
    state: State<'_, AppState>,
    employee_id: String,
) -> CmdResult<Option<OnboardingPlan>> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| service.onboarding_for(employee_id))
}

#[tauri::command(rename_all = "snake_case")]
fn complete_onboarding_step(
    state: State<'_, AppState>,
    employee_id: String,
    step_key: String,
) -> CmdResult<OnboardingPlan> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| {
        service.complete_onboarding_step(employee_id, &step_key)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn skip_onboarding_step(
    state: State<'_, AppState>,
    employee_id: String,
    step_key: String,
    reason: String,
) -> CmdResult<OnboardingPlan> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| {
        service.skip_onboarding_step(employee_id, &step_key, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn create_contract(
    state: State<'_, AppState>,
    input: CreateContractInput,
) -> CmdResult<hragents_core::people::Contract> {
    with_service(&state, |service| service.create_contract(input))
}

#[tauri::command(rename_all = "snake_case")]
fn list_contracts(
    state: State<'_, AppState>,
    employee_id: Option<String>,
) -> CmdResult<Vec<hragents_core::people::Contract>> {
    let employee_id = employee_id
        .as_deref()
        .map(parse_id::<EmployeeId>)
        .transpose()?;
    with_service(&state, |service| service.list_contracts(employee_id))
}

#[tauri::command(rename_all = "snake_case")]
fn terminate_contract(
    state: State<'_, AppState>,
    contract_id: String,
    on: String,
) -> CmdResult<hragents_core::people::Contract> {
    let contract_id: hragents_core::ids::ContractId = parse_id(&contract_id)?;
    let on = BusinessDate::parse(&on).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| {
        service.terminate_contract(contract_id, on)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn create_job_requisition(
    state: State<'_, AppState>,
    input: hragents_ipc::JobRequisitionInput,
) -> CmdResult<hragents_core::hiring::Job> {
    with_service(&state, |service| service.create_job_requisition(input))
}

#[tauri::command(rename_all = "snake_case")]
fn decide_job_requisition(
    state: State<'_, AppState>,
    job_id: String,
    approve: bool,
    note: String,
) -> CmdResult<hragents_core::hiring::Job> {
    let job_id: JobId = parse_id(&job_id)?;
    with_service(&state, |service| {
        service.decide_job_requisition(job_id, approve, &note)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn fad_report(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<hragents_core::hiring::FadReport> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| service.fad_report(application_id))
}

#[tauri::command(rename_all = "snake_case")]
fn dck_report(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<hragents_core::hiring::DckReport> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| service.dck_report(application_id))
}

#[tauri::command(rename_all = "snake_case")]
fn confirm_fad_reject(
    state: State<'_, AppState>,
    application_id: String,
    reason: String,
) -> CmdResult<hragents_core::hiring::Application> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.confirm_fad_reject(application_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn record_assessment(
    state: State<'_, AppState>,
    input: hragents_ipc::RecordAssessmentInput,
) -> CmdResult<hragents_core::hiring::Assessment> {
    with_service(&state, |service| service.record_assessment(input))
}

#[tauri::command(rename_all = "snake_case")]
fn override_assessment(
    state: State<'_, AppState>,
    assessment_id: String,
    reason: String,
) -> CmdResult<hragents_core::hiring::Assessment> {
    let assessment_id: hragents_core::ids::AssessmentId = parse_id(&assessment_id)?;
    with_service(&state, |service| {
        service.override_assessment(assessment_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn assessments_for(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<Vec<hragents_core::hiring::Assessment>> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| service.assessments_for(application_id))
}

#[tauri::command(rename_all = "snake_case")]
fn set_talent_pool(
    state: State<'_, AppState>,
    application_id: String,
    enabled: bool,
    note: Option<String>,
) -> CmdResult<hragents_core::hiring::Application> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.set_talent_pool(application_id, enabled, note.as_deref().unwrap_or(""))
    })
}

#[tauri::command(rename_all = "snake_case")]
fn request_user_interview(
    state: State<'_, AppState>,
    application_id: String,
    note: Option<String>,
) -> CmdResult<hragents_core::approvals::ApprovalRequest> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.request_user_interview(application_id, note.as_deref().unwrap_or(""))
    })
}

#[tauri::command(rename_all = "snake_case")]
fn pending_approvals_for_application(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<Vec<hragents_core::approvals::ApprovalRequest>> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.pending_approvals_for_application(application_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn record_final_review(
    state: State<'_, AppState>,
    input: hragents_ipc::FinalReviewInput,
) -> CmdResult<hragents_core::hiring::Assessment> {
    with_service(&state, |service| service.record_final_review(input))
}

#[tauri::command(rename_all = "snake_case")]
fn recommendation(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<hragents_ipc::RecommendationView> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| service.recommendation(application_id))
}

#[tauri::command(rename_all = "snake_case")]
async fn export_career_jobs(state: State<'_, AppState>, path: String) -> CmdResult<u64> {
    let approved = state.take_approved_path(&path)?;
    with_service_blocking(&state, move |service| service.export_career_jobs(&approved)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn import_web_applications(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<hragents_ipc::WebImportOutcome> {
    let approved = state.take_approved_path(&path)?;
    with_service_blocking(&state, move |service| {
        service.import_web_applications_from_path(&approved)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn list_jobs(state: State<'_, AppState>) -> CmdResult<Vec<hragents_core::hiring::Job>> {
    with_service(&state, |service| service.list_jobs())
}

#[tauri::command(rename_all = "snake_case")]
fn job_rubric(
    state: State<'_, AppState>,
    job_id: String,
) -> CmdResult<Option<hragents_core::hiring::Rubric>> {
    let job_id: JobId = parse_id(&job_id)?;
    with_service(&state, |service| service.job_rubric(job_id))
}

#[tauri::command(rename_all = "snake_case")]
fn save_job_rubric(
    state: State<'_, AppState>,
    job_id: String,
    rubric: Rubric,
) -> CmdResult<hragents_core::hiring::Rubric> {
    let job_id: JobId = parse_id(&job_id)?;
    with_service(&state, |service| service.save_job_rubric(job_id, rubric))
}

#[tauri::command(rename_all = "snake_case")]
fn import_candidate(
    state: State<'_, AppState>,
    input: ImportCandidateInput,
) -> CmdResult<(hragents_core::hiring::Candidate, Application)> {
    with_service(&state, |service| service.import_candidate(input))
}

#[tauri::command(rename_all = "snake_case")]
fn begin_import_batch(
    state: State<'_, AppState>,
    job_id: String,
    files: Vec<BatchFileMeta>,
) -> CmdResult<String> {
    let job_id: JobId = parse_id(&job_id)?;
    with_service(&state, |service| service.begin_import_batch(job_id, files))
}

#[tauri::command(rename_all = "snake_case")]
async fn stage_import_batch_chunk(
    state: State<'_, AppState>,
    batch_id: String,
    position: i64,
    offset: i64,
    chunk_base64: String,
    last: bool,
) -> CmdResult<BatchStageProgress> {
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| {
            service.stage_import_batch_chunk(&batch_id, position, offset, &chunk_base64, last)
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("batch stage task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
async fn commit_import_batch(
    state: State<'_, AppState>,
    batch_id: String,
) -> CmdResult<BatchOutcome> {
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| service.commit_import_batch(&batch_id))
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("batch commit task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
async fn grant_batch_consent(state: State<'_, AppState>, batch_id: String) -> CmdResult<usize> {
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| service.grant_batch_consent(&batch_id))
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("batch consent task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
async fn score_import_batch(
    state: State<'_, AppState>,
    batch_id: String,
) -> CmdResult<BatchScoreOutcome> {
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| service.score_import_batch(&batch_id))
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("batch scoring task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
fn list_import_batches(state: State<'_, AppState>) -> CmdResult<Vec<ImportBatchView>> {
    with_service(&state, |service| service.list_import_batches())
}

#[tauri::command(rename_all = "snake_case")]
fn cancel_import_batch(state: State<'_, AppState>, batch_id: String) -> CmdResult<()> {
    with_service(&state, |service| service.cancel_import_batch(&batch_id))
}

fn validate_legacy_import_path(
    data_dir: &std::path::Path,
    path: &std::path::Path,
) -> CmdResult<()> {
    let canonical = std::fs::canonicalize(path).map_err(|error| CommandError {
        code: "E_IMPORT_PATH".into(),
        message: format!("resolve import file: {error}"),
    })?;
    let metadata = std::fs::metadata(&canonical).map_err(|error| CommandError {
        code: "E_IMPORT_PATH".into(),
        message: format!("read import file: {error}"),
    })?;
    if !metadata.is_file() {
        return Err(CommandError {
            code: "E_IMPORT_PATH".into(),
            message: "the legacy import must be a regular JSON file".into(),
        });
    }
    if metadata.len() > 100 * 1024 * 1024 {
        return Err(CommandError {
            code: "E_IMPORT_PATH".into(),
            message: "the legacy import is larger than 100 MB".into(),
        });
    }
    let protected = [
        data_dir.join("hragents.db"),
        data_dir.join("hragents.key"),
        data_dir.join("hragents.keys.json"),
        data_dir.join("documents"),
    ];
    for path in protected {
        let Ok(path) = std::fs::canonicalize(path) else {
            continue;
        };
        if canonical == path || canonical.starts_with(&path) {
            return Err(CommandError {
                code: "E_IMPORT_PATH".into(),
                message: "the import path points at live HRAgents data".into(),
            });
        }
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn pick_save_file(
    state: State<'_, AppState>,
    default_name: String,
    filter_name: String,
    extension: String,
) -> CmdResult<Option<String>> {
    // Packaged-e2e harness only: the native dialog cannot be driven by
    // CDP, so when the harness sets HRAGENTS_E2E_DATA_DIR the save goes
    // to <dir>/<default file name> (still single-use approved). Inert
    // in production (the env var is never set there).
    if let Ok(dir) = std::env::var("HRAGENTS_E2E_DATA_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).map_err(|error| CommandError {
            code: "E_DIALOG".into(),
            message: format!("e2e save dir: {error}"),
        })?;
        let mut file_name = std::path::Path::new(&default_name)
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("export")
            .to_owned();
        if std::path::Path::new(&file_name).extension().is_none() && !extension.is_empty() {
            file_name = format!("{file_name}.{extension}");
        }
        let canonical = state.approve_path(&dir.join(file_name))?;
        return Ok(Some(canonical.to_string_lossy().into_owned()));
    }
    let Some(app) = state.app_handle.get().cloned() else {
        return Err(CommandError {
            code: "E_DIALOG".into(),
            message: "the application window is not ready".into(),
        });
    };
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_file_name(&default_name)
            .add_filter(&filter_name, &[extension.as_str()])
            .blocking_save_file()
    })
    .await
    .map_err(|error| CommandError {
        code: "E_DIALOG".into(),
        message: format!("save dialog failed: {error}"),
    })?;
    match picked {
        None => Ok(None),
        Some(path) => {
            let path = path.into_path().map_err(|error| CommandError {
                code: "E_DIALOG".into(),
                message: format!("save dialog path: {error}"),
            })?;
            // Register the choice with the shell (single-use); export
            // commands only write to paths approved here, never to a
            // renderer-supplied string.
            let canonical = state.approve_path(&path)?;
            Ok(Some(canonical.to_string_lossy().into_owned()))
        }
    }
}

/// Native open dialog for restore archives: the user picks the file, the
/// shell registers the canonical path as single-use approved, and
/// `restore_backup_set` will only consume a path picked here.
#[tauri::command(rename_all = "snake_case")]
async fn pick_open_file(
    state: State<'_, AppState>,
    filter_name: String,
    extension: String,
) -> CmdResult<Option<String>> {
    let Some(app) = state.app_handle.get().cloned() else {
        return Err(CommandError {
            code: "E_DIALOG".into(),
            message: "the application window is not ready".into(),
        });
    };
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .add_filter(&filter_name, &[extension.as_str()])
            .blocking_pick_file()
    })
    .await
    .map_err(|error| CommandError {
        code: "E_DIALOG".into(),
        message: format!("open dialog failed: {error}"),
    })?;
    match picked {
        None => Ok(None),
        Some(path) => {
            let path = path.into_path().map_err(|error| CommandError {
                code: "E_DIALOG".into(),
                message: format!("open dialog path: {error}"),
            })?;
            let canonical = state.approve_path(&path)?;
            Ok(Some(canonical.to_string_lossy().into_owned()))
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
async fn legacy_import_pick(
    state: State<'_, AppState>,
) -> CmdResult<Option<hragents_ipc::import::ImportOutcome>> {
    let Some(app) = state.app_handle.get().cloned() else {
        return Err(CommandError {
            code: "E_IMPORT_PATH".into(),
            message: "the application window is not ready".into(),
        });
    };
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .add_filter("HRAgents export", &["json"])
            .blocking_pick_file()
    })
    .await
    .map_err(|error| CommandError {
        code: "E_IMPORT_PATH".into(),
        message: format!("file picker failed: {error}"),
    })?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|error| CommandError {
        code: "E_IMPORT_PATH".into(),
        message: format!("file picker path: {error}"),
    })?;
    validate_legacy_import_path(&state.data_dir, &path)?;
    let canonical = std::fs::canonicalize(&path).map_err(|error| CommandError {
        code: "E_IMPORT_PATH".into(),
        message: format!("resolve import file: {error}"),
    })?;
    let preview = with_service(&state, |service| {
        // Previewing an import is an administrator-lane read: narrow
        // payroll seats must not stage bulk employee/payroll imports.
        service.require_full_access()?;
        hragents_ipc::import::dry_run(service.store(), &canonical)
    })?;
    *state
        .pending_legacy_import
        .lock()
        .map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })? = Some(canonical);
    Ok(Some(preview))
}

#[tauri::command(rename_all = "snake_case")]
async fn legacy_import_commit(
    state: State<'_, AppState>,
    password: String,
) -> CmdResult<hragents_ipc::import::ImportOutcome> {
    let path = state
        .pending_legacy_import
        .lock()
        .map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "state is poisoned".into(),
        })?
        .take()
        .ok_or_else(|| CommandError {
            code: "E_IMPORT_PATH".into(),
            message: "choose a legacy export first".into(),
        })?;
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| {
            // Fresh password + administrator lane; slice receipts are
            // attributed to this named operator (M-audit: never system).
            let actor = service.reauth_admin_actor(&password)?;
            let backups = handle.data_dir.join("backups");
            hragents_store::security::protect_dir(&backups).map_err(AppError::Export)?;
            let backup = backups.join(format!(
                "pre-import-{}.hrbackup",
                hragents_core::time::UtcInstant::now().millis()
            ));
            service.backup_set_system(&backup)?;
            hragents_ipc::import::commit(service.store_mut(), &path, "legacy-import-ui", &actor)
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("legacy import task failed: {error}"),
    })?
}

fn setting_is_readable(key: &str) -> bool {
    matches!(
        key,
        "ui.theme"
            | "ui.language"
            | "security.idle_lock_minutes"
            | "payroll.workweek_mask"
            | "ask.retention_days"
    )
}

#[tauri::command(rename_all = "snake_case")]
fn setting_get(state: State<'_, AppState>, key: String) -> CmdResult<Option<serde_json::Value>> {
    if !setting_is_readable(&key) {
        return Err(CommandError {
            code: "E_SETTING_READONLY".into(),
            message: format!("{key} is not a renderer-readable preference"),
        });
    }
    with_service(&state, |service| Ok(service.store().setting(&key)?))
}

#[tauri::command(rename_all = "snake_case")]
fn setting_set(state: State<'_, AppState>, key: String, value: serde_json::Value) -> CmdResult<()> {
    let valid = match key.as_str() {
        "ui.theme" => value
            .as_str()
            .is_some_and(|value| matches!(value, "light" | "dark" | "system")),
        "ui.language" => value
            .as_str()
            .is_some_and(|value| matches!(value, "en" | "id")),
        // payroll.workweek_mask is intentionally NOT renderer-writable
        // here: it shapes every prorated payroll line, so changing it is a
        // consequential, audited service operation — never a silent
        // page-level preference write.
        // ask.retention_days is intentionally NOT renderer-writable
        // here: retention is a compliance decision, so it goes through
        // the audited `set_ask_retention_days` service (reauth + audit).
        _ => false,
    };
    if !valid {
        return Err(CommandError {
            code: "E_SETTING_READONLY".into(),
            message: format!("{key} is not a writable UI preference"),
        });
    }
    with_service(&state, |service| {
        // Read-only auditor seats mutate nothing — UI preferences are a
        // write like any other (the renderer fails silently on refusal).
        let session = service
            .current_session()
            .map_err(|_| hragents_ipc::AppError::Unauthenticated)?;
        if !session.role.can_mutate() {
            return Err(hragents_ipc::AppError::Domain(
                hragents_core::error::DomainError::Forbidden,
            ));
        }
        let now = hragents_core::time::UtcInstant::now();
        service.store_mut().transact(|tx| {
            tx.set_setting(&key, &value, now)?;
            Ok(())
        })?;
        Ok(())
    })
}

/// Change the payroll workweek mask. Re-auth + audit live in the service;
/// this command only forwards the validated mask.
#[tauri::command(rename_all = "snake_case")]
fn set_workweek_mask(state: State<'_, AppState>, mask: u64, password: String) -> CmdResult<()> {
    if !(1..=127).contains(&mask) {
        return Err(CommandError {
            code: "E_WORKWEEK_MASK".into(),
            message: "the workweek mask must mark at least one day (1..=127)".into(),
        });
    }
    with_service(&state, |service| {
        service.reauth(&password)?;
        service.set_workweek_mask(mask as u8)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn workweek_mask(state: State<'_, AppState>) -> CmdResult<u8> {
    with_service(&state, |service| service.workweek_mask())
}

/// Set Ask-history retention. Re-auth + audit live in the service.
#[tauri::command(rename_all = "snake_case")]
fn set_ask_retention_days(
    state: State<'_, AppState>,
    days: u64,
    password: String,
) -> CmdResult<()> {
    if !(1..=3_650).contains(&days) {
        return Err(CommandError {
            code: "E_RETENTION_DAYS".into(),
            message: "ask retention must be between 1 and 3,650 days".into(),
        });
    }
    with_service(&state, |service| {
        service.reauth(&password)?;
        service.set_ask_retention_days(days)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn set_idle_lock_minutes(
    state: State<'_, AppState>,
    minutes: u64,
    password: String,
) -> CmdResult<()> {
    if !(1..=120).contains(&minutes) {
        return Err(CommandError {
            code: "E_IDLE_LOCK".into(),
            message: "idle lock must be between 1 and 120 minutes".into(),
        });
    }
    with_service(&state, |service| {
        service.reauth(&password)?;
        service.set_idle_lock_minutes(minutes)
    })?;
    state.idle_limit_minutes.store(minutes, Ordering::Relaxed);
    state.touch();
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn provider_config(
    state: State<'_, AppState>,
) -> CmdResult<Option<hragents_ipc::agent_helpers::ProviderConfigView>> {
    with_service(&state, |service| service.provider_config())
}

#[tauri::command(rename_all = "snake_case")]
fn set_provider_config(
    state: State<'_, AppState>,
    request: Option<hragents_ipc::agent_helpers::SetProviderRequest>,
) -> CmdResult<Option<hragents_ipc::agent_helpers::ProviderConfigView>> {
    with_service(&state, |service| service.set_provider_config(request))
}

#[tauri::command(rename_all = "snake_case")]
fn provider_presets(
    state: State<'_, AppState>,
) -> CmdResult<Vec<hragents_agents::provider::ProviderPreset>> {
    with_service(&state, |service| service.provider_presets())
}

#[tauri::command(rename_all = "snake_case")]
async fn list_provider_models(
    state: State<'_, AppState>,
    provider: String,
    api_key: String,
    base_url: Option<String>,
) -> CmdResult<Vec<String>> {
    with_service_blocking(&state, move |service| {
        service.list_provider_models(&provider, &api_key, base_url)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn provider_last_check(
    state: State<'_, AppState>,
) -> CmdResult<Option<hragents_ipc::agent_helpers::ProviderCheckView>> {
    with_service(&state, |service| service.provider_last_check())
}

#[tauri::command(rename_all = "snake_case")]
async fn test_provider_connection(
    state: State<'_, AppState>,
) -> CmdResult<hragents_ipc::agent_helpers::ProviderCheckView> {
    with_service_blocking(&state, |service| service.test_provider_connection()).await
}

#[tauri::command(rename_all = "snake_case")]
fn ask_history(state: State<'_, AppState>) -> CmdResult<Vec<hragents_ipc::agent_helpers::AskTurn>> {
    with_service(&state, |service| service.ask_history())
}

#[tauri::command(rename_all = "snake_case")]
fn ask_proposal_cancel(state: State<'_, AppState>, proposal_id: String) -> CmdResult<()> {
    with_service(&state, |service| service.ask_proposal_cancel(&proposal_id))
}

#[tauri::command(rename_all = "snake_case")]
fn ask_clear(state: State<'_, AppState>) -> CmdResult<u64> {
    with_service(&state, |service| service.ask_clear())
}

#[tauri::command(rename_all = "snake_case")]
fn evaluate_from_text(
    state: State<'_, AppState>,
    application_id: String,
    document_text: String,
    rubric: Rubric,
) -> CmdResult<EvaluationView> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.evaluate_from_text(application_id, &document_text, rubric)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn extract_and_evaluate(
    state: State<'_, AppState>,
    application_id: String,
    document_id: String,
    rubric: Rubric,
) -> CmdResult<EvaluationView> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    let document_id: DocumentId = parse_id(&document_id)?;
    with_service(&state, |service| {
        service.extract_and_evaluate(application_id, document_id, rubric)
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn extract_with_provider(
    state: State<'_, AppState>,
    application_id: String,
    document_text: String,
    rubric: Rubric,
) -> CmdResult<EvaluationView> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service_blocking(&state, move |service| {
        service.extract_with_provider(application_id, &document_text, rubric)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn create_interview_session(
    state: State<'_, AppState>,
    application_id: String,
    schedule_proposal_id: Option<String>,
) -> CmdResult<hragents_core::interview::InterviewSession> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    let schedule_proposal_id = schedule_proposal_id
        .as_deref()
        .map(parse_id::<hragents_core::ids::ScheduleId>)
        .transpose()?;
    with_service(&state, |service| {
        service.create_interview_session(application_id, schedule_proposal_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn list_interview_sessions(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<Vec<hragents_ipc::interview_services::InterviewView>> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.list_interview_sessions(application_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn generate_interview_guide(
    state: State<'_, AppState>,
    session_id: String,
) -> CmdResult<hragents_ipc::interview_services::InterviewView> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service_blocking(&state, move |service| {
        service.generate_interview_guide(session_id)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn confirm_interview_guide(
    state: State<'_, AppState>,
    session_id: String,
    questions: Vec<hragents_core::interview::InterviewQuestion>,
) -> CmdResult<hragents_ipc::interview_services::InterviewView> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service(&state, |service| {
        service.confirm_interview_guide(session_id, questions)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn save_interview_transcript(
    state: State<'_, AppState>,
    session_id: String,
    transcript: String,
    consent_attested: bool,
) -> CmdResult<hragents_ipc::interview_services::InterviewView> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service(&state, |service| {
        service.save_interview_transcript(session_id, &transcript, consent_attested)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn read_interview_transcript(state: State<'_, AppState>, session_id: String) -> CmdResult<String> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service(&state, |service| {
        service.read_interview_transcript(session_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn extract_interview_evidence(
    state: State<'_, AppState>,
    session_id: String,
) -> CmdResult<hragents_ipc::interview_services::InterviewView> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service_blocking(&state, move |service| {
        service.extract_interview_evidence(session_id)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn save_interview_scorecard(
    state: State<'_, AppState>,
    session_id: String,
    ratings: Vec<hragents_core::interview::ScorecardRating>,
    submit: bool,
) -> CmdResult<hragents_ipc::interview_services::InterviewView> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service(&state, |service| {
        service.save_interview_scorecard(session_id, ratings, submit)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn submit_interview(
    state: State<'_, AppState>,
    session_id: String,
) -> CmdResult<hragents_ipc::interview_services::InterviewView> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service(&state, |service| service.submit_interview(session_id))
}

#[tauri::command(rename_all = "snake_case")]
async fn draft_interview_summary(
    state: State<'_, AppState>,
    session_id: String,
) -> CmdResult<hragents_ipc::interview_services::InterviewView> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service_blocking(&state, move |service| {
        service.draft_interview_summary(session_id)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn confirm_interview_summary(
    state: State<'_, AppState>,
    session_id: String,
    final_text: String,
) -> CmdResult<hragents_ipc::interview_services::InterviewView> {
    let session_id: hragents_core::ids::InterviewSessionId = parse_id(&session_id)?;
    with_service(&state, |service| {
        service.confirm_interview_summary(session_id, &final_text)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn evaluation_for(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<Option<hragents_core::hiring::Evaluation>> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| service.evaluation_for(application_id))
}

#[tauri::command(rename_all = "snake_case")]
fn request_rejection_override(
    state: State<'_, AppState>,
    application_id: String,
    reason: String,
) -> CmdResult<Option<hragents_core::approvals::ApprovalRequest>> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.request_rejection_override(application_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn decide_approval(
    state: State<'_, AppState>,
    approval_id: String,
    approve: bool,
    note: String,
) -> CmdResult<hragents_core::approvals::ApprovalRequest> {
    with_service(&state, |service| {
        service.decide_approval(&approval_id, approve, &note)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn reject_candidate(
    state: State<'_, AppState>,
    application_id: String,
    reason: String,
) -> CmdResult<Application> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.reject_candidate(application_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn list_applications_page(
    state: State<'_, AppState>,
    job_id: Option<String>,
    stage: Option<String>,
    query: Option<String>,
    sort: Option<String>,
    limit: usize,
    offset: usize,
) -> CmdResult<hragents_ipc::Page<Application>> {
    let job_id = job_id.as_deref().map(parse_id::<JobId>).transpose()?;
    with_service(&state, |service| {
        service.list_applications_page(job_id, stage, query, sort, limit, offset)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn candidate(
    state: State<'_, AppState>,
    candidate_id: String,
) -> CmdResult<hragents_core::hiring::Candidate> {
    let candidate_id: hragents_core::ids::CandidateId = parse_id(&candidate_id)?;
    with_service(&state, |service| service.candidate(candidate_id))
}

#[tauri::command(rename_all = "snake_case")]
fn application(state: State<'_, AppState>, application_id: String) -> CmdResult<Application> {
    let application_id: hragents_core::ids::ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| service.application(application_id))
}

#[tauri::command(rename_all = "snake_case")]
fn applications_for_candidate(
    state: State<'_, AppState>,
    candidate_id: String,
) -> CmdResult<Vec<Application>> {
    let candidate_id: hragents_core::ids::CandidateId = parse_id(&candidate_id)?;
    with_service(&state, |service| {
        service.applications_for_candidate(candidate_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn create_leave_type(
    state: State<'_, AppState>,
    name: String,
    days: i32,
    paid: Option<bool>,
) -> CmdResult<LeaveType> {
    with_service(&state, |service| {
        service.create_leave_type_full(&name, days, paid.unwrap_or(true))
    })
}

#[tauri::command(rename_all = "snake_case")]
fn list_leave_types(state: State<'_, AppState>) -> CmdResult<Vec<LeaveType>> {
    with_service(&state, |service| service.list_leave_types())
}

#[tauri::command(rename_all = "snake_case")]
fn list_leave_requests(
    state: State<'_, AppState>,
    status: Option<String>,
    employee_id: Option<String>,
    from_date: Option<String>,
    to_date: Option<String>,
) -> CmdResult<Vec<hragents_core::leave::LeaveRequest>> {
    let status = match status.as_deref() {
        None => None,
        Some("pending") => Some(hragents_core::leave::LeaveStatus::Pending),
        Some("approved") => Some(hragents_core::leave::LeaveStatus::Approved),
        Some("rejected") => Some(hragents_core::leave::LeaveStatus::Rejected),
        Some("cancelled") => Some(hragents_core::leave::LeaveStatus::Cancelled),
        Some(other) => {
            return Err(CommandError {
                code: "E_LEAVE_STATUS".into(),
                message: format!("unknown leave status {other}"),
            });
        }
    };
    let employee_id = match employee_id.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => Some(parse_id::<EmployeeId>(raw)?),
    };
    let parse_window_date =
        |raw: &Option<String>| -> CmdResult<Option<hragents_core::time::BusinessDate>> {
            match raw.as_deref().map(str::trim) {
                None | Some("") => Ok(None),
                Some(value) => hragents_core::time::BusinessDate::parse(value)
                    .map(Some)
                    .map_err(|error| CommandError {
                        code: "E_DATE".into(),
                        message: error.to_string(),
                    }),
            }
        };
    let range = match (parse_window_date(&from_date)?, parse_window_date(&to_date)?) {
        (Some(from), Some(to)) => Some((from, to)),
        _ => None,
    };
    with_service(&state, |service| {
        service.list_leave_requests_filtered(status, employee_id, range)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn leave_balances(state: State<'_, AppState>, year: i32) -> CmdResult<Vec<LeaveBalance>> {
    with_service(&state, |service| service.leave_balances(year))
}

#[tauri::command(rename_all = "snake_case")]
fn leave_calendar(
    state: State<'_, AppState>,
    year: i32,
    month: u32,
) -> CmdResult<hragents_ipc::LeaveCalendar> {
    with_service(&state, |service| service.leave_calendar(year, month))
}

#[tauri::command(rename_all = "snake_case")]
fn set_operator_role(
    state: State<'_, AppState>,
    operator_id: String,
    role: String,
    current_password: String,
) -> CmdResult<hragents_ipc::OperatorView> {
    let operator_id: hragents_core::ids::OperatorId = parse_id(&operator_id)?;
    let role = match role.as_str() {
        "hr_operator" => hragents_core::Role::HrOperator,
        "hr_admin" => hragents_core::Role::HrAdmin,
        "payroll_preparer" => hragents_core::Role::PayrollPreparer,
        "payroll_approver" => hragents_core::Role::PayrollApprover,
        "read_only_auditor" => hragents_core::Role::ReadOnlyAuditor,
        other => {
            return Err(CommandError {
                code: "E_ROLE".into(),
                message: format!("unknown operator role {other}"),
            });
        }
    };
    with_service(&state, |service| {
        service.reauth(&current_password)?;
        service.set_operator_role(operator_id, role)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn list_operators(state: State<'_, AppState>) -> CmdResult<Vec<hragents_ipc::OperatorView>> {
    with_service(&state, |service| service.list_operators())
}

#[tauri::command(rename_all = "snake_case")]
fn create_operator(
    state: State<'_, AppState>,
    display_name: String,
    username: String,
    password: String,
    current_password: String,
    role: Option<String>,
) -> CmdResult<hragents_ipc::OperatorView> {
    let role = match role.as_deref() {
        None | Some("hr_operator") => hragents_core::Role::HrOperator,
        Some("hr_admin") => hragents_core::Role::HrAdmin,
        Some("payroll_preparer") => hragents_core::Role::PayrollPreparer,
        Some("payroll_approver") => hragents_core::Role::PayrollApprover,
        Some("read_only_auditor") => hragents_core::Role::ReadOnlyAuditor,
        Some(other) => {
            return Err(CommandError {
                code: "E_ROLE".into(),
                message: format!("unknown operator role {other}"),
            });
        }
    };
    let (view, current_username) = with_service(&state, |service| {
        service.reauth(&current_password)?;
        let current_username = service.session_username().unwrap_or_default().to_owned();
        let view = service.create_operator(&display_name, &username, &password, role)?;
        Ok((view, current_username))
    })?;
    let mut vault =
        hragents_store::keyvault::KeyVault::load(&state.data_dir)?.ok_or(CommandError {
            code: "E_VAULT".into(),
            message: "the key vault is missing".into(),
        })?;
    let wrap = hragents_store::keyvault::VaultOperator {
        operator_id: view.id.clone(),
        username: view.username.clone(),
        display_name: view.display_name.clone(),
    };
    if let Err(error) = vault.add_operator(wrap, &password, &current_username, &current_password) {
        let operator_id: hragents_core::ids::OperatorId = parse_id(&view.id)?;
        let _ = with_service(&state, |service| {
            service.set_operator_active(operator_id, false)
        });
        return Err(error.into());
    }
    Ok(view)
}

#[tauri::command(rename_all = "snake_case")]
fn disable_operator(
    state: State<'_, AppState>,
    operator_id: String,
    current_password: String,
) -> CmdResult<hragents_ipc::OperatorView> {
    let operator_id_parsed: hragents_core::ids::OperatorId = parse_id(&operator_id)?;
    // The vault wrap is intentionally RETAINED on disable: both login
    // paths reject inactive operators, and deleting the wrap would make
    // reactivation impossible (re-wrapping needs the operator's own
    // password, which an admin does not have).
    with_service(&state, |service| {
        service.reauth(&current_password)?;
        service.set_operator_active(operator_id_parsed, false)
    })
}

/// Permanently remove a DISABLED operator's vault wrap, freeing their
/// seat-cap slot. The database row and its audit history stay; only
/// the sign-in wrap goes (re-enabling afterwards is impossible — this
/// is the leaver path, distinct from temporary disable).
#[tauri::command(rename_all = "snake_case")]
fn remove_operator_vault_wrap(
    state: State<'_, AppState>,
    operator_id: String,
    current_password: String,
) -> CmdResult<()> {
    let operator_id_parsed: hragents_core::ids::OperatorId = parse_id(&operator_id)?;
    with_service(&state, |service| {
        service.reauth(&current_password)?;
        service.check_remove_operator_vault_wrap(operator_id_parsed)
    })?;
    let mut vault =
        hragents_store::keyvault::KeyVault::load(&state.data_dir)?.ok_or(CommandError {
            code: "E_VAULT".into(),
            message: "the key vault is missing".into(),
        })?;
    vault.remove_operator(&operator_id)?;
    with_service(&state, |service| {
        service.record_security_event(
            "operator.vault_wrap_removed",
            serde_json::json!({"operator_id": operator_id}),
        )
    })?;
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn enable_operator(
    state: State<'_, AppState>,
    operator_id: String,
    current_password: String,
) -> CmdResult<hragents_ipc::OperatorView> {
    let operator_id_parsed: hragents_core::ids::OperatorId = parse_id(&operator_id)?;
    with_service(&state, |service| {
        service.reauth(&current_password)?;
        service.set_operator_active(operator_id_parsed, true)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn rate_tables(state: State<'_, AppState>) -> CmdResult<Vec<hragents_core::payroll::RateTable>> {
    with_service(&state, |service| service.rate_tables())
}

#[tauri::command(rename_all = "snake_case")]
fn set_leave_entitlement(
    state: State<'_, AppState>,
    employee_id: String,
    leave_type_id: String,
    year: i32,
    days: i32,
) -> CmdResult<LeaveBalance> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    let leave_type_id: LeaveTypeId = parse_id(&leave_type_id)?;
    with_service(&state, |service| {
        service.set_leave_entitlement(employee_id, leave_type_id, year, days)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn leave_workdays(
    state: State<'_, AppState>,
    start: String,
    end: String,
    half_day_start: bool,
    half_day_end: bool,
) -> CmdResult<i32> {
    let start: BusinessDate = start.parse().map_err(|_| CommandError {
        code: "E_DATE".into(),
        message: "start must be YYYY-MM-DD".into(),
    })?;
    let end: BusinessDate = end.parse().map_err(|_| CommandError {
        code: "E_DATE".into(),
        message: "end must be YYYY-MM-DD".into(),
    })?;
    with_service(&state, |service| {
        service.leave_workdays(start, end, half_day_start, half_day_end)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn record_leave(state: State<'_, AppState>, input: RecordLeaveInput) -> CmdResult<LeaveView> {
    with_service(&state, |service| service.record_leave(input))
}

#[tauri::command(rename_all = "snake_case")]
fn decide_leave(
    state: State<'_, AppState>,
    request_id: String,
    approve: bool,
    note: String,
) -> CmdResult<LeaveView> {
    let request_id: LeaveRequestId = parse_id(&request_id)?;
    with_service(&state, |service| {
        service.decide_leave(request_id, approve, &note)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn cancel_leave(
    state: State<'_, AppState>,
    request_id: String,
    reason: String,
) -> CmdResult<LeaveView> {
    let request_id: LeaveRequestId = parse_id(&request_id)?;
    with_service(&state, |service| service.cancel_leave(request_id, &reason))
}

#[tauri::command(rename_all = "snake_case")]
fn public_holidays(
    state: State<'_, AppState>,
) -> CmdResult<Vec<hragents_core::calendar::PublicHoliday>> {
    with_service(&state, |service| service.public_holidays())
}

#[tauri::command(rename_all = "snake_case")]
fn add_public_holiday(
    state: State<'_, AppState>,
    date: String,
    name: String,
) -> CmdResult<hragents_core::calendar::PublicHoliday> {
    let date = BusinessDate::parse(&date).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| service.add_public_holiday(date, &name))
}

#[tauri::command(rename_all = "snake_case")]
fn remove_public_holiday(state: State<'_, AppState>, date: String) -> CmdResult<bool> {
    let date = BusinessDate::parse(&date).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| service.remove_public_holiday(date))
}

#[tauri::command(rename_all = "snake_case")]
fn upsert_rate_table(state: State<'_, AppState>, table: RateTable) -> CmdResult<RateTable> {
    with_service(&state, |service| service.upsert_rate_table(table))
}

#[tauri::command(rename_all = "snake_case")]
fn verify_rate_table(
    state: State<'_, AppState>,
    table_id: String,
    source_note: String,
) -> CmdResult<RateTable> {
    let table_id: RateTableId = parse_id(&table_id)?;
    with_service(&state, |service| {
        service.verify_rate_table(table_id, &source_note)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn seed_demo_rate_tables(state: State<'_, AppState>, effective_from: String) -> CmdResult<()> {
    let effective_from = BusinessDate::parse(&effective_from).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| {
        service.seed_demo_rate_tables(effective_from)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn statutory_reviews(state: State<'_, AppState>) -> CmdResult<Vec<StatutoryReview>> {
    with_service(&state, |service| service.statutory_reviews())
}

#[tauri::command(rename_all = "snake_case")]
fn rate_table_review_status(
    state: State<'_, AppState>,
) -> CmdResult<Vec<hragents_core::statutory::StatutoryReviewStatus>> {
    with_service(&state, |service| service.rate_table_review_status())
}

#[tauri::command(rename_all = "snake_case")]
fn thr_policy_review_status(
    state: State<'_, AppState>,
) -> CmdResult<hragents_core::statutory::StatutoryReviewStatus> {
    with_service(&state, |service| service.thr_policy_review_status())
}

#[tauri::command(rename_all = "snake_case")]
fn record_statutory_review(
    state: State<'_, AppState>,
    input: RecordStatutoryReviewInput,
) -> CmdResult<StatutoryReview> {
    with_service(&state, |service| service.record_statutory_review(input))
}

#[tauri::command(rename_all = "snake_case")]
async fn export_statutory_packet(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<StatutoryPacketExport> {
    let path = state
        .take_approved_path(&path)?
        .to_string_lossy()
        .into_owned();
    with_service_blocking(&state, move |service| {
        service.export_statutory_review_packet(path)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn export_annual_reconciliation(
    state: State<'_, AppState>,
    year: i32,
    path: String,
) -> CmdResult<AnnualReportExport> {
    let path = state
        .take_approved_path(&path)?
        .to_string_lossy()
        .into_owned();
    with_service(&state, |service| {
        service.export_annual_reconciliation(year, path)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn set_compensation(
    state: State<'_, AppState>,
    input: SetCompensationInput,
) -> CmdResult<hragents_core::compensation::Compensation> {
    with_service(&state, |service| service.set_compensation(input))
}

#[tauri::command(rename_all = "snake_case")]
fn list_compensations(
    state: State<'_, AppState>,
    employee_id: String,
) -> CmdResult<Vec<hragents_core::compensation::Compensation>> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| service.list_compensations(employee_id))
}

#[tauri::command(rename_all = "snake_case")]
fn compensation_for(
    state: State<'_, AppState>,
    employee_id: String,
    on: String,
) -> CmdResult<Option<hragents_core::compensation::Compensation>> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    let on = BusinessDate::parse(&on).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| service.compensation_for(employee_id, on))
}

#[tauri::command(rename_all = "snake_case")]
async fn compute_payroll_from_preview(
    state: State<'_, AppState>,
    kind: String,
    period: String,
    decisions: Vec<PayrollDecision>,
) -> CmdResult<PayrollView> {
    let kind = match kind.as_str() {
        "monthly" => PayrollKind::Monthly,
        "thr" => PayrollKind::Thr,
        "final" => PayrollKind::Final,
        "adjustment" => PayrollKind::Adjustment,
        other => {
            return Err(CommandError {
                code: "E_PAYROLL_KIND".into(),
                message: format!("unknown payroll kind {other}"),
            });
        }
    };
    let period = BusinessDate::parse(&period).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| {
            service.compute_payroll_from_preview(kind, period, decisions)
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("payroll task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
fn set_thr_policy(state: State<'_, AppState>, policy: String) -> CmdResult<()> {
    with_service(&state, |service| service.set_thr_policy(&policy))
}

#[tauri::command(rename_all = "snake_case")]
fn set_thr_pph21_policy(state: State<'_, AppState>, withhold: bool) -> CmdResult<()> {
    with_service(&state, |service| service.set_thr_pph21_policy(withhold))
}

#[tauri::command(rename_all = "snake_case")]
fn create_loan(
    state: State<'_, AppState>,
    employee_id: String,
    principal_sen: i64,
    monthly_installment_sen: i64,
    start_date: String,
    note: Option<String>,
) -> CmdResult<hragents_core::loans::EmployeeLoan> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    let start_date = BusinessDate::parse(&start_date).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| {
        service.create_loan(hragents_ipc::CreateLoanInput {
            employee_id,
            principal_sen,
            monthly_installment_sen,
            start_date,
            note,
        })
    })
}

#[tauri::command(rename_all = "snake_case")]
fn loans(
    state: State<'_, AppState>,
    employee_id: Option<String>,
) -> CmdResult<Vec<hragents_core::loans::EmployeeLoan>> {
    let employee_id = employee_id
        .map(|id| parse_id::<EmployeeId>(&id))
        .transpose()?;
    with_service(&state, |service| service.loans(employee_id))
}

#[tauri::command(rename_all = "snake_case")]
fn close_loan(
    state: State<'_, AppState>,
    loan_id: String,
    reason: String,
) -> CmdResult<hragents_core::loans::EmployeeLoan> {
    let loan_id: LoanId = parse_id(&loan_id)?;
    with_service(&state, |service| service.close_loan(loan_id, &reason))
}

#[tauri::command(rename_all = "snake_case")]
async fn annual_tax_reconciliation(
    state: State<'_, AppState>,
    year: i32,
) -> CmdResult<hragents_core::payroll::AnnualTaxReconciliation> {
    with_service_blocking(&state, move |service| {
        service.annual_tax_reconciliation(year)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn payroll_period_info(state: State<'_, AppState>, period: String) -> CmdResult<PayrollPeriodInfo> {
    let period = BusinessDate::parse(&period).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| service.payroll_period_info(period))
}

#[tauri::command(rename_all = "snake_case")]
async fn payroll_preview(
    state: State<'_, AppState>,
    period: String,
    kind: Option<hragents_core::payroll::PayrollKind>,
) -> CmdResult<hragents_ipc::PayrollPreview> {
    let period = BusinessDate::parse(&period).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    let kind = kind.unwrap_or(hragents_core::payroll::PayrollKind::Monthly);
    with_service_blocking(&state, move |service| {
        service.payroll_preview_for_kind(period, kind)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn payroll_preview_drafts(
    state: State<'_, AppState>,
    kind: hragents_core::payroll::PayrollKind,
    period: String,
) -> CmdResult<serde_json::Value> {
    let period = BusinessDate::parse(&period).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| {
        service.payroll_preview_drafts(kind, period)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn save_payroll_preview_drafts(
    state: State<'_, AppState>,
    kind: hragents_core::payroll::PayrollKind,
    period: String,
    drafts: serde_json::Value,
) -> CmdResult<()> {
    let period = BusinessDate::parse(&period).map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: error.to_string(),
    })?;
    with_service(&state, |service| {
        service.save_payroll_preview_drafts(kind, period, drafts)
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn export_payroll(
    state: State<'_, AppState>,
    run_id: String,
    path: String,
    operation_id: String,
) -> CmdResult<u64> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    if operation_id.trim().is_empty() {
        return Err(CommandError {
            code: "E_OPERATION".into(),
            message: "an export needs an operation id".into(),
        });
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut operations = state.operations.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "operation registry is poisoned".into(),
        })?;
        if operations.contains_key(&operation_id) {
            return Err(CommandError {
                code: "E_OPERATION".into(),
                message: "that operation id is already running".into(),
            });
        }
        operations.insert(operation_id.clone(), Arc::clone(&cancel));
    }
    // Any early exit after registration must unregister, or the id is
    // burned (with its cancel flag) until the next lock clears the map.
    let approved = match state.take_approved_path(&path) {
        Ok(approved) => approved,
        Err(error) => {
            if let Ok(mut operations) = state.operations.lock() {
                operations.remove(&operation_id);
            }
            return Err(error);
        }
    };
    let path = approved.to_string_lossy().into_owned();
    let handle = state.handle();
    let app = state.app_handle.get().cloned();
    let progress_id = operation_id.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let progress_app = app;
        let progress_id = progress_id;
        handle.with_service_sync(|service| {
            service.export_payroll_xlsx_with_progress(
                run_id,
                path,
                move |current, total| {
                    if let Some(app) = &progress_app {
                        let _ = app.emit(
                            "operation-progress",
                            serde_json::json!({
                                "operation_id": progress_id,
                                "kind": "payroll_export",
                                "current": current,
                                "total": total,
                            }),
                        );
                    }
                },
                || cancel.load(Ordering::Relaxed),
            )
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("payroll export task failed: {error}"),
    });
    if let Ok(mut operations) = state.operations.lock() {
        operations.remove(&operation_id);
    }
    result?
}

#[tauri::command(rename_all = "snake_case")]
fn cancel_operation(state: State<'_, AppState>, operation_id: String) -> CmdResult<()> {
    let operations = state.operations.lock().map_err(|_| CommandError {
        code: "E_STATE".into(),
        message: "operation registry is poisoned".into(),
    })?;
    let Some(cancel) = operations.get(&operation_id) else {
        return Err(CommandError {
            code: "E_OPERATION".into(),
            message: "no running operation with that id".into(),
        });
    };
    cancel.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn resolve_payroll_anomaly(
    state: State<'_, AppState>,
    run_id: String,
    code: String,
    employee_id: Option<String>,
    note: String,
) -> CmdResult<PayrollRun> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    let employee_id: Option<EmployeeId> = employee_id.map(|raw| parse_id(&raw)).transpose()?;
    with_service(&state, |service| {
        service.resolve_payroll_anomaly(run_id, &code, employee_id, &note)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn resolve_payroll_anomaly_bulk(
    state: State<'_, AppState>,
    run_id: String,
    code: String,
    note: String,
) -> CmdResult<PayrollRun> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    with_service(&state, |service| {
        service.resolve_payroll_anomaly_bulk(run_id, &code, &note)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn approve_payroll(state: State<'_, AppState>, run_id: String) -> CmdResult<PayrollRun> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    with_service(&state, |service| service.approve_payroll(run_id))
}

#[tauri::command(rename_all = "snake_case")]
fn supersede_payroll(
    state: State<'_, AppState>,
    run_id: String,
    reason: String,
) -> CmdResult<PayrollRun> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    with_service(&state, |service| service.supersede_payroll(run_id, &reason))
}

#[tauri::command(rename_all = "snake_case")]
fn payroll_run_summaries_page(
    state: State<'_, AppState>,
    limit: usize,
    offset: usize,
) -> CmdResult<hragents_ipc::Page<hragents_ipc::PayrollRunSummary>> {
    with_service(&state, |service| {
        service.payroll_run_summaries_page(limit, offset)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn payroll_run(state: State<'_, AppState>, run_id: String) -> CmdResult<PayrollRun> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    with_service(&state, |service| service.payroll_run(run_id))
}

#[tauri::command(rename_all = "snake_case")]
fn payslip(
    state: State<'_, AppState>,
    run_id: String,
    employee_id: String,
) -> CmdResult<PayslipView> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| service.payslip(run_id, employee_id))
}

#[tauri::command(rename_all = "snake_case")]
async fn export_payslips_html(
    state: State<'_, AppState>,
    run_id: String,
    path: String,
    labels: hragents_ipc::PayslipLabelsInput,
) -> CmdResult<u64> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    let approved = state.take_approved_path(&path)?;
    with_service_blocking(&state, move |service| {
        service.export_payslips_html(run_id, &approved, &labels)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn payslips_bulk(state: State<'_, AppState>, run_id: String) -> CmdResult<Vec<PayslipView>> {
    let run_id: PayrollRunId = parse_id(&run_id)?;
    with_service(&state, |service| service.payslips_bulk(run_id))
}

#[tauri::command(rename_all = "snake_case")]
fn reminders(state: State<'_, AppState>) -> CmdResult<Vec<hragents_core::reminders::Reminder>> {
    with_service(&state, |service| service.reminders())
}

#[tauri::command(rename_all = "snake_case")]
fn notifications(
    state: State<'_, AppState>,
    include_dismissed: bool,
) -> CmdResult<Vec<hragents_core::notifications::Notification>> {
    // Polled every minute by the shell: must not count as activity or
    // the idle lock can never fire while the window is open.
    with_service_no_touch(&state, |service| service.notifications(include_dismissed))
}

#[tauri::command(rename_all = "snake_case")]
fn mark_notification_read(state: State<'_, AppState>, id: String) -> CmdResult<bool> {
    with_service(&state, |service| service.mark_notification_read(&id))
}

#[tauri::command(rename_all = "snake_case")]
fn dismiss_notification(state: State<'_, AppState>, id: String) -> CmdResult<bool> {
    with_service(&state, |service| service.dismiss_notification(&id))
}

#[tauri::command(rename_all = "snake_case")]
fn outbox_pending(
    state: State<'_, AppState>,
) -> CmdResult<Vec<hragents_core::hiring_comms::CandidateMessage>> {
    with_service(&state, |service| service.outbox_pending())
}

#[tauri::command(rename_all = "snake_case")]
fn import_attendance_csv(
    state: State<'_, AppState>,
    csv: String,
) -> CmdResult<AttendanceCsvOutcome> {
    with_service(&state, |service| service.import_attendance_csv(&csv))
}

/// Streaming file import for month-end volumes (220k rows): the path
/// is single-use dialog-approved, the file never transits the
/// renderer as text.
#[tauri::command(rename_all = "snake_case")]
async fn import_attendance_file(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<AttendanceCsvOutcome> {
    let approved = state.take_approved_path(&path)?;
    let handle = state.handle();
    // Phased orchestration: each phase takes the service lock briefly
    // (begin validates, each chunk commits 2,000 rows, finish
    // receipts) so a 220k-row month-end import never holds the lock
    // — and freezes payroll work — for its whole duration.
    tauri::async_runtime::spawn_blocking(move || {
        let begin =
            handle.with_service_sync(|service| service.begin_attendance_file_import(&approved))?;
        if !begin.errors.is_empty() || begin.rows_total == 0 {
            return Ok(AttendanceCsvOutcome {
                imported: 0,
                skipped: 0,
                errors: begin.errors,
            });
        }
        let mut imported = 0usize;
        let mut skipped = 0usize;
        let mut offset = 0usize;
        let mut chunks = 0usize;
        loop {
            let chunk = handle.with_service_sync(|service| {
                service.commit_attendance_file_chunk(&approved, &begin.file_sha256, offset, 2_000)
            })?;
            imported += chunk.inserted;
            skipped += chunk.skipped;
            chunks += 1;
            offset = chunk.next_offset;
            if chunk.done {
                break;
            }
        }
        handle.with_service_sync(|service| {
            service.finish_attendance_file_import(
                &approved,
                &begin.file_sha256,
                imported,
                skipped,
                chunks,
            )
        })?;
        Ok(AttendanceCsvOutcome {
            imported,
            skipped,
            errors: Vec::new(),
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("attendance import task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
fn create_shift(
    state: State<'_, AppState>,
    name: String,
    start_minute: i64,
    end_minute: i64,
    grace_minutes: i64,
    workdays_mask: u8,
) -> CmdResult<hragents_core::attendance::Shift> {
    with_service(&state, |service| {
        service.create_shift(
            &name,
            start_minute,
            end_minute,
            grace_minutes,
            workdays_mask,
        )
    })
}

#[tauri::command(rename_all = "snake_case")]
fn list_shifts(state: State<'_, AppState>) -> CmdResult<Vec<hragents_core::attendance::Shift>> {
    with_service(&state, |service| service.list_shifts())
}

#[tauri::command(rename_all = "snake_case")]
fn record_checkin(
    state: State<'_, AppState>,
    employee_id: String,
    date: String,
    in_minute: i64,
    out_minute: i64,
    source: String,
    note: Option<String>,
) -> CmdResult<hragents_core::attendance::Checkin> {
    let employee_id: hragents_core::ids::EmployeeId = parse_id(&employee_id)?;
    let date: hragents_core::time::BusinessDate = date.parse().map_err(|error| CommandError {
        code: "E_DATE".into(),
        message: format!("date must be YYYY-MM-DD: {error}"),
    })?;
    let source = match source.as_str() {
        "import" => hragents_core::attendance::CheckinSource::Import,
        "manual" => hragents_core::attendance::CheckinSource::Manual,
        other => {
            return Err(CommandError {
                code: "E_SOURCE".into(),
                message: format!("unknown check-in source {other}"),
            });
        }
    };
    with_service(&state, |service| {
        service.record_checkin(employee_id, date, in_minute, out_minute, source, note)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn attendance_summary(
    state: State<'_, AppState>,
    employee_id: String,
    shift_id: Option<String>,
    year: i32,
    month: u32,
) -> CmdResult<hragents_core::attendance::AttendanceSummary> {
    let employee_id: hragents_core::ids::EmployeeId = parse_id(&employee_id)?;
    let shift_id = shift_id
        .as_deref()
        .map(parse_id::<hragents_core::ids::ShiftId>)
        .transpose()?;
    with_service(&state, |service| {
        service.attendance_summary(employee_id, shift_id, year, month)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn company_report(
    state: State<'_, AppState>,
    year: Option<i32>,
) -> CmdResult<hragents_core::reports::CompanyReport> {
    with_service(&state, |service| service.company_report_year(year))
}

#[tauri::command(rename_all = "snake_case")]
fn org_tree(state: State<'_, AppState>) -> CmdResult<Vec<(String, String, String)>> {
    with_service(&state, |service| service.org_tree())
}

#[tauri::command(rename_all = "snake_case")]
fn set_job_status(
    state: State<'_, AppState>,
    job_id: String,
    status: String,
) -> CmdResult<hragents_core::hiring::Job> {
    let job_id: hragents_core::ids::JobId = parse_id(&job_id)?;
    with_service(&state, |service| service.set_job_status(job_id, &status))
}

#[tauri::command(rename_all = "snake_case")]
fn advance_application(
    state: State<'_, AppState>,
    application_id: String,
    stage: String,
) -> CmdResult<hragents_core::hiring::Application> {
    let application_id: hragents_core::ids::ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.advance_application(application_id, &stage)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn message_mailto(state: State<'_, AppState>, message_id: String) -> CmdResult<String> {
    let message_id: hragents_core::ids::MessageId = parse_id(&message_id)?;
    with_service(&state, |service| service.message_mailto(message_id))
}

#[tauri::command(rename_all = "snake_case")]
fn interview_ics(state: State<'_, AppState>, proposal_id: String) -> CmdResult<String> {
    let proposal_id: hragents_core::ids::ScheduleId = parse_id(&proposal_id)?;
    with_service(&state, |service| service.interview_ics(proposal_id))
}

#[tauri::command(rename_all = "snake_case")]
fn employee(state: State<'_, AppState>, employee_id: String) -> CmdResult<Employee> {
    let employee_id: EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| service.employee(employee_id))
}

#[tauri::command(rename_all = "snake_case")]
fn employee_file(state: State<'_, AppState>, employee_id: String) -> CmdResult<serde_json::Value> {
    let employee_id: hragents_core::ids::EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| service.employee_file(employee_id))
}

#[tauri::command(rename_all = "snake_case")]
fn rank_applications(
    state: State<'_, AppState>,
    job_id: String,
) -> CmdResult<Vec<hragents_ipc::agent_helpers::RankedApplication>> {
    let job_id: hragents_core::ids::JobId = parse_id(&job_id)?;
    with_service(&state, |service| service.rank_applications(job_id))
}

#[tauri::command(rename_all = "snake_case")]
fn payroll_readiness(
    state: State<'_, AppState>,
    run_id: String,
) -> CmdResult<hragents_ipc::agent_helpers::PayrollReadiness> {
    let run_id: hragents_core::ids::PayrollRunId = parse_id(&run_id)?;
    with_service(&state, |service| service.payroll_readiness(run_id))
}

#[tauri::command(rename_all = "snake_case")]
fn attendance_findings(
    state: State<'_, AppState>,
    employee_id: String,
    shift_id: Option<String>,
    year: i32,
    month: u32,
) -> CmdResult<Vec<hragents_ipc::agent_helpers::AttendanceFinding>> {
    let employee_id: hragents_core::ids::EmployeeId = parse_id(&employee_id)?;
    let shift_id = shift_id
        .as_deref()
        .map(parse_id::<hragents_core::ids::ShiftId>)
        .transpose()?;
    with_service(&state, |service| {
        service.attendance_findings(employee_id, shift_id, year, month)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn list_checkins(
    state: State<'_, AppState>,
    employee_id: String,
    year: i32,
    month: u32,
) -> CmdResult<Vec<hragents_core::attendance::Checkin>> {
    let employee_id: hragents_core::ids::EmployeeId = parse_id(&employee_id)?;
    with_service(&state, |service| {
        service.list_checkins(employee_id, year, month)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn update_checkin(
    state: State<'_, AppState>,
    checkin_id: String,
    in_minute: i64,
    out_minute: i64,
    note: Option<String>,
) -> CmdResult<hragents_core::attendance::Checkin> {
    let checkin_id: hragents_core::ids::CheckinId = parse_id(&checkin_id)?;
    with_service(&state, |service| {
        service.update_checkin(checkin_id, in_minute, out_minute, note)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn delete_checkin(state: State<'_, AppState>, checkin_id: String) -> CmdResult<()> {
    let checkin_id: hragents_core::ids::CheckinId = parse_id(&checkin_id)?;
    with_service(&state, |service| service.delete_checkin(checkin_id))
}

#[tauri::command(rename_all = "snake_case")]
fn document_health(
    state: State<'_, AppState>,
) -> CmdResult<hragents_ipc::agent_helpers::DocumentHealth> {
    with_service(&state, |service| service.document_health())
}

#[tauri::command(rename_all = "snake_case")]
fn daily_briefing(
    state: State<'_, AppState>,
) -> CmdResult<hragents_ipc::agent_helpers::DailyBriefing> {
    with_service(&state, |service| service.daily_briefing())
}

#[tauri::command(rename_all = "snake_case")]
async fn agent_act(
    state: State<'_, AppState>,
    question: String,
    operation_id: Option<String>,
) -> CmdResult<hragents_ipc::agent_loop::AgentResult> {
    let cancel = Arc::new(AtomicBool::new(false));
    let operation_id = operation_id.filter(|value| !value.trim().is_empty());
    if let Some(id) = &operation_id {
        let mut operations = state.operations.lock().map_err(|_| CommandError {
            code: "E_STATE".into(),
            message: "operation registry is poisoned".into(),
        })?;
        if operations.contains_key(id) {
            return Err(CommandError {
                code: "E_OPERATION".into(),
                message: "that operation id is already running".into(),
            });
        }
        operations.insert(id.clone(), Arc::clone(&cancel));
    }
    let question_flag = Arc::clone(&cancel);
    // Lock-free turn: the loop acquires the service mutex only for brief
    // snapshot/tool/persist phases (DesktopTurnLock), so Lock and every
    // other command stay responsive while the provider is thinking.
    let handle = state.handle();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut lock = DesktopTurnLock { handle };
        AppService::run_agent_turn_with_lock(&mut lock, &question, None, &question_flag)
            .map_err(CommandError::from)
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("background task failed: {error}"),
    });
    // Unregister even on join failure: `?` here would strand the id.
    if let Some(id) = &operation_id
        && let Ok(mut operations) = state.operations.lock()
    {
        operations.remove(id);
    }
    match result {
        Ok(inner) => inner,
        Err(error) => Err(error),
    }
}

/// Confirm-time execution of an agent proposal. Execution is bound to the
/// persisted proposal record (`proposal_id`): the service loads the stored
/// kind/payload, atomically claims it pending -> executing, re-validates
/// canonically, and applies fresh-password gates for reauth kinds. The
/// renderer supplies only the id (and password for reauth kinds) — never
/// the payload that runs. Returns the human-readable done line.
#[tauri::command(rename_all = "snake_case")]
fn agent_execute_proposal(
    state: State<'_, AppState>,
    kind: String,
    payload: serde_json::Value,
    password: Option<String>,
    proposal_id: Option<String>,
) -> CmdResult<String> {
    let proposal_id = proposal_id
        .filter(|value| !value.trim().is_empty())
        .ok_or(CommandError {
            code: "E_AGENT_PROPOSAL_ID".into(),
            message:
                "this proposal has no persisted record; ask again so it can be confirmed safely"
                    .into(),
        })?;
    let _ = (&kind, &payload);
    with_service(&state, |service| {
        service.execute_agent_proposal_by_id(&proposal_id, password.as_deref())
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn audit_verify(
    state: State<'_, AppState>,
) -> CmdResult<hragents_core::audit::AuditVerification> {
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| service.audit_verify())
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("audit task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
fn audit_anchor_status(
    state: State<'_, AppState>,
) -> CmdResult<hragents_store::audit_anchor::AuditAnchorStatus> {
    with_service(&state, |service| service.audit_anchor_status())
}

fn open_anchor_repair_database(
    state: &AppState,
    username: &str,
    password: &str,
) -> CmdResult<AppService> {
    let mut vault =
        hragents_store::keyvault::KeyVault::load(&state.data_dir)?.ok_or(CommandError {
            code: "E_VAULT".into(),
            message: "the key vault is missing; recover with the 64-hex key".into(),
        })?;
    let unlocked = vault.unlock(username, password)?;
    let resumed = hragents_store::rotation::resume(&state.data_dir, &state.db_path)?;
    let active_key = resumed.clone().unwrap_or_else(|| unlocked.db_key.clone());
    if active_key != unlocked.db_key {
        vault.set_db_key(&active_key, &unlocked.username, password)?;
        let _ =
            hragents_store::keyfile::retire(&hragents_store::keyfile::key_path(&state.data_dir));
    }
    if resumed.is_some() {
        hragents_store::rotation::finish(&state.data_dir)?;
    }
    // No anchor healing here: the repair flow owns anchor rewrites, and a
    // just-resumed rotation legitimately presents as Missing for it.
    AppService::open_encrypted(&state.db_path, &active_key).map_err(Into::into)
}

#[tauri::command(rename_all = "snake_case")]
fn inspect_audit_anchor(
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> CmdResult<hragents_store::audit_anchor::AuditAnchorStatus> {
    if state.mode() == AppMode::Unlocked {
        return with_service(&state, |service| {
            service.inspect_audit_anchor(&username, password.as_str())
        });
    }
    let mut service = open_anchor_repair_database(&state, &username, &password)?;
    service
        .inspect_audit_anchor(&username, password.as_str())
        .map_err(Into::into)
}

#[tauri::command(rename_all = "snake_case")]
fn repair_audit_anchor(
    state: State<'_, AppState>,
    username: String,
    password: String,
    reason: String,
) -> CmdResult<hragents_store::audit_anchor::AuditAnchorStatus> {
    if state.mode() == AppMode::Unlocked {
        return with_service(&state, |service| {
            service.repair_audit_anchor(&username, password.as_str(), &reason)
        });
    }
    let mut service = open_anchor_repair_database(&state, &username, &password)?;
    service
        .repair_audit_anchor(&username, password.as_str(), &reason)
        .map_err(Into::into)
}

#[tauri::command(rename_all = "snake_case")]
fn reanchor_audit_chain(
    state: State<'_, AppState>,
    username: String,
    password: String,
    reason: String,
    confirmation: String,
) -> CmdResult<hragents_store::audit_anchor::AuditAnchorStatus> {
    if state.mode() == AppMode::Unlocked {
        return with_service(&state, |service| {
            service.reanchor_audit_chain(&username, password.as_str(), &reason, &confirmation)
        });
    }
    let mut service = open_anchor_repair_database(&state, &username, &password)?;
    service
        .reanchor_audit_chain(&username, password.as_str(), &reason, &confirmation)
        .map_err(Into::into)
}

#[tauri::command(rename_all = "snake_case")]
async fn export_diagnostics(state: State<'_, AppState>, path: String) -> CmdResult<u64> {
    let path = state
        .take_approved_path(&path)?
        .to_string_lossy()
        .into_owned();
    with_service_blocking(&state, move |service| {
        let mut bundle = AppService::diagnostic_bundle(service.store())?;
        if let Some(log_path) = hragents_core::logging::path() {
            // Diagnostics must stay PII-free by contract: reference the
            // log file (operator can attach it separately) instead of
            // embedding a raw tail that may contain names/paths.
            bundle["log_file"] = serde_json::json!(log_path.display().to_string());
            bundle["log_tail_included"] = serde_json::json!(false);
        }
        let path = std::path::PathBuf::from(path);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| AppError::Export(error.to_string()))?;
        }
        let bytes = serde_json::to_vec_pretty(&bundle)
            .map_err(|error| AppError::Export(error.to_string()))?;
        std::fs::write(&path, &bytes).map_err(|error| AppError::Export(error.to_string()))?;
        hragents_store::security::protect_path(&path).map_err(AppError::Export)?;
        // An export that cannot be audited must not survive on disk
        // (parity with `export_audit`): remove the file and fail.
        if let Err(error) = service.record_security_event(
            "diagnostics.exported",
            serde_json::json!({"bytes": bytes.len(), "path": path.display().to_string()}),
        ) {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        Ok(bytes.len() as u64)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
fn audit_recent_filtered(
    state: State<'_, AppState>,
    filter: String,
    limit: usize,
    offset: usize,
) -> CmdResult<hragents_ipc::AuditPageView> {
    with_service(&state, |service| {
        service.audit_recent_filtered(&filter, limit, offset)
    })
}

#[derive(Debug, Serialize)]
struct DocumentBytes {
    document: Document,
    base64: String,
    size_bytes: usize,
}

#[tauri::command(rename_all = "snake_case")]
async fn upload_document(
    state: State<'_, AppState>,
    owner_type: String,
    owner_id: String,
    filename: String,
    mime_type: String,
    base64: String,
    expires_on: Option<String>,
) -> CmdResult<Document> {
    use base64::Engine;
    let expires_on = expires_on
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            value.parse::<BusinessDate>().map_err(|_| CommandError {
                code: "E_DATE".into(),
                message: "expiry must be YYYY-MM-DD".into(),
            })
        })
        .transpose()?;
    // Length pre-check before decoding: a locked app must not allocate for
    // a giant base64 argument it is going to refuse (25 MB document cap,
    // base64 expands by 4/3).
    const MAX_DOCUMENT_BYTES: usize = 25 * 1024 * 1024;
    if base64.len() > MAX_DOCUMENT_BYTES * 4 / 3 + 8 {
        return Err(CommandError {
            code: "E_DOCUMENT_TOO_LARGE".into(),
            message: "documents are capped at 25 MB".into(),
        });
    }
    if state.mode() != AppMode::Unlocked {
        return Err(CommandError {
            code: "E_UNAUTHENTICATED".into(),
            message: "sign in to upload documents".into(),
        });
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&base64)
        .map_err(|error| CommandError {
            code: "E_DOCUMENT_ENCODING".into(),
            message: format!("file content is not valid base64: {error}"),
        })?;
    let owner = match owner_type.as_str() {
        "employee" => DocumentOwnerType::Employee,
        "candidate" => DocumentOwnerType::Candidate,
        "company" => DocumentOwnerType::Company,
        "payroll_run" => DocumentOwnerType::PayrollRun,
        other => {
            return Err(CommandError {
                code: "E_OWNER_TYPE".into(),
                message: format!("unknown document owner type {other}"),
            });
        }
    };
    if bytes.len() > 25 * 1024 * 1024 {
        return Err(CommandError {
            code: "E_DOCUMENT_TOO_LARGE".into(),
            message: "documents are capped at 25 MB".into(),
        });
    }
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| {
            service.upload_document_with_expiry(
                owner, &owner_id, &filename, &mime_type, bytes, expires_on,
            )
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("upload task failed: {error}"),
    })?
}

// Tauri command args are the IPC contract with the renderer; grouping them
// into a struct only to satisfy the lint would change the JS call shape.
#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
async fn replace_document(
    state: State<'_, AppState>,
    document_id: String,
    filename: String,
    mime_type: String,
    base64: String,
    expires_on: Option<String>,
    tags: Vec<String>,
    reason: String,
) -> CmdResult<Document> {
    use base64::Engine;
    let expires_on = expires_on
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            value.parse::<BusinessDate>().map_err(|_| CommandError {
                code: "E_DATE".into(),
                message: "expiry must be YYYY-MM-DD".into(),
            })
        })
        .transpose()?;
    // Same locked-app allocation guard as upload_document (25 MB cap).
    const MAX_DOCUMENT_BYTES: usize = 25 * 1024 * 1024;
    if base64.len() > MAX_DOCUMENT_BYTES * 4 / 3 + 8 {
        return Err(CommandError {
            code: "E_DOCUMENT_TOO_LARGE".into(),
            message: "documents are capped at 25 MB".into(),
        });
    }
    if state.mode() != AppMode::Unlocked {
        return Err(CommandError {
            code: "E_UNAUTHENTICATED".into(),
            message: "sign in to replace documents".into(),
        });
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&base64)
        .map_err(|error| CommandError {
            code: "E_DOCUMENT_ENCODING".into(),
            message: format!("file content is not valid base64: {error}"),
        })?;
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(CommandError {
            code: "E_DOCUMENT_TOO_LARGE".into(),
            message: "documents are capped at 25 MB".into(),
        });
    }
    let document_id: DocumentId = parse_id(&document_id)?;
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| {
            service.replace_document(
                document_id,
                hragents_ipc::document_replace::DocumentReplaceInput {
                    filename,
                    mime_type,
                    bytes,
                    expires_on,
                    tags,
                },
                &reason,
            )
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("replace task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
fn delete_document(
    state: State<'_, AppState>,
    document_id: String,
    reason: String,
) -> CmdResult<()> {
    let document_id: DocumentId = parse_id(&document_id)?;
    with_service(&state, |service| {
        service.delete_document(document_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn list_documents(
    state: State<'_, AppState>,
    owner_type: String,
    owner_id: String,
) -> CmdResult<Vec<Document>> {
    let owner = match owner_type.as_str() {
        "employee" => DocumentOwnerType::Employee,
        "candidate" => DocumentOwnerType::Candidate,
        "company" => DocumentOwnerType::Company,
        "payroll_run" => DocumentOwnerType::PayrollRun,
        other => {
            return Err(CommandError {
                code: "E_OWNER_TYPE".into(),
                message: format!("unknown document owner type {other}"),
            });
        }
    };
    with_service(&state, |service| service.list_documents(owner, &owner_id))
}

#[tauri::command(rename_all = "snake_case")]
fn search_documents(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
    owner_type: Option<String>,
    status: Option<String>,
    expires_before: Option<String>,
) -> CmdResult<Vec<Document>> {
    let owner = match owner_type.as_deref() {
        None | Some("") => None,
        Some("employee") => Some(DocumentOwnerType::Employee),
        Some("candidate") => Some(DocumentOwnerType::Candidate),
        Some("company") => Some(DocumentOwnerType::Company),
        Some("payroll_run") => Some(DocumentOwnerType::PayrollRun),
        Some(other) => {
            return Err(CommandError {
                code: "E_OWNER_TYPE".into(),
                message: format!("unknown document owner type {other}"),
            });
        }
    };
    with_service(&state, |service| {
        service.search_documents_filtered(
            &query,
            limit.unwrap_or(200),
            owner,
            status.as_deref(),
            expires_before.as_deref(),
        )
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn read_document(
    state: State<'_, AppState>,
    document_id: String,
) -> CmdResult<DocumentBytes> {
    use base64::Engine;
    let document_id: DocumentId = parse_id(&document_id)?;
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| {
            let (document, bytes) = service.read_document(document_id)?;
            Ok(DocumentBytes {
                document,
                base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                size_bytes: bytes.len(),
            })
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("document read task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
async fn read_document_raw(
    state: State<'_, AppState>,
    document_id: String,
) -> CmdResult<tauri::ipc::Response> {
    let document_id: DocumentId = parse_id(&document_id)?;
    let handle = state.handle();
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| {
            let (_document, bytes) = service.read_document(document_id)?;
            Ok::<Vec<u8>, AppError>(bytes)
        })
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("document read task failed: {error}"),
    })??;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command(rename_all = "snake_case")]
async fn verify_document(state: State<'_, AppState>, document_id: String) -> CmdResult<Document> {
    let document_id: DocumentId = parse_id(&document_id)?;
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || {
        handle.with_service_sync(|service| service.verify_document(document_id))
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("verify task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
async fn export_audit(
    state: State<'_, AppState>,
    path: String,
    limit: Option<usize>,
) -> CmdResult<u64> {
    let path = state
        .take_approved_path(&path)?
        .to_string_lossy()
        .into_owned();
    let handle = state.handle();
    // Phased: verify + stream-write on the read-only connection with
    // NO service lock held (a multi-year chain verify is minutes of
    // CPU), then a brief locked receipt. Entries are bounded by the
    // verified total so concurrent appends cannot extend the export.
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<u64> {
        use std::io::Write;
        let path_buf = std::path::PathBuf::from(&path);
        let written = handle.with_read_store(|store| {
            let export_error = |message: String| hragents_ipc::AppError::Export(message);
            if let Some(parent) = path_buf.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent).map_err(|error| export_error(error.to_string()))?;
            }
            let verification = store.verify_audit()?;
            let total = verification.entries;
            let mut file = std::io::BufWriter::new(
                std::fs::File::create(&path_buf)
                    .map_err(|error| export_error(format!("write audit export: {error}")))?,
            );
            let header = format!(
                "{{\"exported_at\": {}, \"verification\": {}, \"chain\": [",
                serde_json::to_string(&hragents_core::time::UtcInstant::now().to_string())
                    .map_err(|error| export_error(error.to_string()))?,
                serde_json::to_string(&verification)
                    .map_err(|error| export_error(error.to_string()))?,
            );
            file.write_all(header.as_bytes())
                .map_err(|error| export_error(format!("write audit export: {error}")))?;
            let written = std::cell::Cell::new(0usize);
            let mut write_entry =
                |entry: &hragents_core::audit::AuditEntry| -> Result<(), hragents_ipc::AppError> {
                    if written.get() > 0 {
                        file.write_all(b",").map_err(|error| {
                            export_error(format!("write audit export: {error}"))
                        })?;
                    }
                    file.write_all(
                        serde_json::to_string(entry)
                            .map_err(|error| export_error(error.to_string()))?
                            .as_bytes(),
                    )
                    .map_err(|error| export_error(format!("write audit export: {error}")))?;
                    written.set(written.get() + 1);
                    Ok(())
                };
            match limit {
                Some(limit) => {
                    let keep = limit.clamp(1, 1_000_000);
                    for entry in &store.audit_recent(keep)? {
                        write_entry(entry)?;
                    }
                }
                None => {
                    let mut offset = 0usize;
                    while offset < total {
                        let page = store.audit_entries_page(offset, 500)?;
                        if page.is_empty() {
                            break;
                        }
                        offset += page.len();
                        for entry in &page {
                            if written.get() >= total {
                                break;
                            }
                            write_entry(entry)?;
                        }
                    }
                }
            }
            file.write_all(format!("], \"entries\": {}}}", written.get()).as_bytes())
                .map_err(|error| export_error(format!("write audit export: {error}")))?;
            file.flush()
                .map_err(|error| export_error(format!("write audit export: {error}")))?;
            drop(file);
            hragents_store::security::protect_path(&path_buf).map_err(export_error)?;
            Ok(written.get())
        })?;
        let size = std::fs::metadata(&path_buf)
            .map_err(|error| CommandError {
                code: "E_EXPORT".into(),
                message: format!("stat audit export: {error}"),
            })?
            .len();
        handle
            .with_service_sync(|service| service.finalize_audit_export(&path_buf, written, size))?;
        Ok(size)
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("export task failed: {error}"),
    })?
}

#[tauri::command(rename_all = "snake_case")]
async fn search(state: State<'_, AppState>, query: String) -> CmdResult<SearchView> {
    let handle = state.handle();
    tauri::async_runtime::spawn_blocking(move || handle.search_readonly(&query))
        .await
        .map_err(|error| CommandError {
            code: "E_JOIN".into(),
            message: format!("search task failed: {error}"),
        })?
}

#[tauri::command(rename_all = "snake_case")]
fn search_candidates(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> CmdResult<Vec<hragents_core::hiring::Candidate>> {
    with_service(&state, |service| {
        service.search_candidates(&query, limit.unwrap_or(30))
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn search_employees(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> CmdResult<Vec<hragents_core::people::Employee>> {
    with_service(&state, |service| {
        service.search_employees(&query, limit.unwrap_or(10))
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn backup_set(state: State<'_, AppState>, path: String) -> CmdResult<u64> {
    let path = state
        .take_approved_path(&path)?
        .to_string_lossy()
        .into_owned();
    let documents = state.data_dir.join("documents");
    let handle = state.handle();
    // Phased: brief locked snapshot, unlocked hashing/zipping, brief
    // locked receipt — the service mutex is not held across create().
    tauri::async_runtime::spawn_blocking(move || {
        let path_buf = std::path::PathBuf::from(&path);
        let (staging_dir, db_key) =
            handle.with_service_sync(|service| service.backup_prepare(&path_buf))?;
        let created = hragents_ipc::backup_set::create(
            &path_buf,
            &staging_dir.join("hragents.db"),
            &documents,
            Some(&staging_dir.join(hragents_store::keyfile::KEY_FILE_NAME)),
            Some(&staging_dir.join("hragents.keys.json")),
            db_key.as_deref(),
        )
        .map_err(CommandError::from);
        let _ = std::fs::remove_dir_all(&staging_dir);
        match created {
            Ok(size) => {
                handle.with_service_sync(|service| service.backup_finalize(&path_buf, size))?;
                Ok(size)
            }
            Err(error) => {
                let _ = handle.with_service_sync(|service| service.backup_abort(&path_buf));
                Err(error)
            }
        }
    })
    .await
    .map_err(|error| CommandError {
        code: "E_JOIN".into(),
        message: format!("backup task failed: {error}"),
    })?
}

// Keep these imports used when the command surface is expanded; they document
// the exact structured shapes the UI sends.
#[allow(dead_code)]
fn _types(_: JobId, _: Evidence, _: Rubric, _: RunScores) {}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // Signed updates from the latest GitHub release. The endpoint and
        // minisign public key live in tauri.conf.json; the private key never
        // leaves the release workflow.
        .plugin(tauri_plugin_updater::Builder::new().build())
        // One process owns the database and scheduler. A second launch focuses
        // the running window instead of opening a second connection.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .setup(|app| {
            let data_dir = if let Some(path) = std::env::var_os("HRAGENTS_DATA_DIR") {
                std::path::PathBuf::from(path)
            } else {
                app.path()
                    .app_local_data_dir()
                    .map_err(|error| Box::<dyn std::error::Error>::from(error.to_string()))?
            };
            std::fs::create_dir_all(&data_dir)?;
            hragents_store::security::protect_dir(&data_dir)
                .map_err(Box::<dyn std::error::Error>::from)?;
            if let Err(error) = hragents_core::logging::init(&data_dir) {
                eprintln!("HRAgents logging unavailable: {error}");
            }
            let _ = hragents_store::security::protect_dir(&data_dir.join("logs"));
            hragents_core::logging::info("app", "desktop shell starting");
            let db_path = data_dir.join("hragents.db");
            // Do not open the database before a password or recovery key
            // unwraps the vault. The mode tells the UI which gate to show.
            let vault = hragents_store::keyvault::KeyVault::load(&data_dir);
            let (mode, company) = match vault {
                Ok(Some(vault)) => {
                    if db_path.exists() {
                        (AppMode::Login, vault.company().map(str::to_owned))
                    } else {
                        (AppMode::Recovery, vault.company().map(str::to_owned))
                    }
                }
                Ok(None) => {
                    let plaintext_old = db_path.with_extension("plaintext-old");
                    if !db_path.exists() && plaintext_old.exists() {
                        // Legacy conversion crashed mid-swap: the real
                        // database is the .plaintext-old copy. Legacy
                        // login resumes the conversion — never offer a
                        // fresh setup over hidden data.
                        (AppMode::Legacy, None)
                    } else if db_path.exists()
                        && hragents_store::keyfile::key_path(&data_dir).exists()
                    {
                        // Interrupted first-run setup (keyfile + empty
                        // encrypted DB, no operator, no vault) would
                        // brick Legacy login forever. Detect the
                        // operator-less DB and offer setup again so it
                        // can enroll the first operator into it.
                        if database_has_no_operators(&data_dir, &db_path) {
                            (AppMode::Setup, None)
                        } else {
                            (AppMode::Legacy, None)
                        }
                    } else if db_path.exists() {
                        (AppMode::Recovery, None)
                    } else {
                        (AppMode::Setup, None)
                    }
                }
                Err(error) => {
                    hragents_core::logging::error(
                        "keyvault",
                        &format!("HRAgents key vault is unreadable: {error}"),
                    );
                    if db_path.exists() || db_path.with_extension("plaintext-old").exists() {
                        (AppMode::Recovery, None)
                    } else {
                        (AppMode::Setup, None)
                    }
                }
            };
            let service: ServiceSlot = Arc::new(Mutex::new(None));
            // A leftover restore journal means a crash interrupted a backup
            // restore. Flag it so login stays blocked until the snapshot is
            // repaired; without this the failure surfaces as a cryptic vault
            // error with the snapshot stranded beside the data directory.
            let restore_interrupted =
                find_restore_journals(&data_dir)
                    .into_iter()
                    .next()
                    .map(|journal| {
                        read_journal_field(&journal, "snapshot")
                            .and_then(|raw| validated_restore_sibling(&data_dir, &raw, true))
                            .map(|path| path.display().to_string())
                            .unwrap_or_else(|| journal.display().to_string())
                    });
            let state = AppState {
                inner: Arc::new(AppStateInner {
                    service: Arc::clone(&service),
                    data_dir: data_dir.clone(),
                    db_path: db_path.clone(),
                    mode: Mutex::new(mode),
                    locked: Mutex::new(None),
                    company: Mutex::new(company),
                    app_handle: OnceLock::new(),
                    last_activity: Mutex::new(Instant::now()),
                    idle_limit_minutes: AtomicU64::new(0),
                    pending_legacy_import: Mutex::new(None),
                    database_key: Mutex::new(None),
                    read_store: Mutex::new(None),
                    operations: Mutex::new(std::collections::HashMap::new()),
                    restore_interrupted: Mutex::new(restore_interrupted),
                    approved_paths: Mutex::new(std::collections::HashSet::new()),
                    portal: Mutex::new(portal_commands::PortalManagerState::new()),
                }),
            };
            let _ = state.app_handle.set(app.handle().clone());
            // Opt-in passwordless start. Runs before the window is managed so
            // the first `app_info` already reports the unlocked company.
            try_remembered_sign_in(&state);
            let hwnd = app
                .get_webview_window("main")
                .and_then(|window| window.hwnd().ok())
                .map(|hwnd| hwnd.0 as isize);
            session_guard::install(state.handle(), hwnd);
            let idle_state = state.handle();
            let portal_state = state.handle();
            app.manage(state);
            // Idle guard: lock in Rust even if the webview is frozen or no
            // command arrives. The UI also reacts to `session-locked`, but the
            // security boundary is here, not in React.
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(30));
                    if idle_state.should_idle_lock() {
                        let _ = idle_state.lock_now("idle");
                    }
                }
            });
            // Attendance-portal lifecycle: reconcile the running LAN
            // server with the saved `attendance.portal` config shortly
            // after login/unlock or a config change.
            std::thread::spawn(move || {
                let mut tick = 0_u32;
                loop {
                    std::thread::sleep(Duration::from_secs(2));
                    portal_state.maybe_sync_portal_server();
                    tick = tick.wrapping_add(1);
                    if tick.is_multiple_of(4) {
                        portal_state.drain_email_outbox_once();
                        portal_state.drain_messaging_outbox_once();
                    }
                }
            });
            // Background jobs: retention sweep, offer-expiry sweep, daily
            // backup, audit verification. Read-only until an operator unlocks;
            // writes land under the unlocked session and are audited.
            let (shutdown_tx, shutdown_rx) = hragents_ipc::scheduler::shutdown_trigger();
            let backend: Arc<tokio::sync::Mutex<dyn hragents_ipc::scheduler::JobBackend>> =
                Arc::new(tokio::sync::Mutex::new(SharedBackend {
                    service: Arc::clone(&service),
                    data_dir: data_dir.clone(),
                }));
            let config = hragents_ipc::scheduler::SchedulerConfig {
                backup_dir: Some(data_dir.join("backups")),
                ..hragents_ipc::scheduler::SchedulerConfig::default()
            };
            tauri::async_runtime::spawn(async move {
                // The worker is detached; the shutdown sender retained in
                // state stops it. No await here: the setup hook must return.
                let _scheduler =
                    hragents_ipc::scheduler::Scheduler::spawn(backend, config, shutdown_rx);
            });
            app.manage(SchedulerState {
                _shutdown: shutdown_tx,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            restart_app,
            company_profile,
            update_company,
            import_employees_csv,
            recover_with_key,
            recover_enroll_operator,
            setup_first_run,
            login,
            logout,
            lock,
            unlock,
            reauth,
            recovery_key,
            rotate_database_key,
            change_password,
            restore_backup_set,
            repair_interrupted_restore,
            set_stay_signed_in,
            stay_signed_in,
            current_session,
            today,
            create_employee,
            update_employee,
            list_employees_page,
            search_employees,
            search_candidates,
            start_onboarding,
            onboarding_for,
            complete_onboarding_step,
            skip_onboarding_step,
            create_job_requisition,
            decide_job_requisition,
            fad_report,
            dck_report,
            confirm_fad_reject,
            record_assessment,
            override_assessment,
            assessments_for,
            set_talent_pool,
            request_user_interview,
            pending_approvals_for_application,
            record_final_review,
            recommendation,
            export_career_jobs,
            import_web_applications,
            create_contract,
            list_contracts,
            terminate_contract,
            list_jobs,
            job_rubric,
            save_job_rubric,
            list_applications_page,
            candidate,
            application,
            applications_for_candidate,
            import_candidate,
            begin_import_batch,
            stage_import_batch_chunk,
            commit_import_batch,
            grant_batch_consent,
            score_import_batch,
            list_import_batches,
            cancel_import_batch,
            legacy_import_pick,
            pick_save_file,
            pick_open_file,
            legacy_import_commit,
            provider_config,
            setting_get,
            setting_set,
            set_idle_lock_minutes,
            set_workweek_mask,
            workweek_mask,
            set_ask_retention_days,
            set_provider_config,
            provider_presets,
            list_provider_models,
            provider_last_check,
            test_provider_connection,
            ask_history,
            ask_proposal_cancel,
            ask_clear,
            agent_act,
            agent_execute_proposal,
            evaluate_from_text,
            extract_and_evaluate,
            extract_with_provider,
            create_interview_session,
            list_interview_sessions,
            generate_interview_guide,
            confirm_interview_guide,
            save_interview_transcript,
            read_interview_transcript,
            extract_interview_evidence,
            save_interview_scorecard,
            submit_interview,
            draft_interview_summary,
            confirm_interview_summary,
            evaluation_for,
            request_rejection_override,
            decide_approval,
            reject_candidate,
            withdraw_application,
            create_leave_type,
            list_leave_types,
            public_holidays,
            add_public_holiday,
            remove_public_holiday,
            list_leave_requests,
            create_review_cycle,
            list_review_cycles,
            set_review_cycle_status,
            create_review_assignment,
            send_review_assignment,
            submit_review_response,
            summarize_review,
            list_review_assignments,
            create_goal,
            update_goal_progress,
            list_goals,
            start_offboarding,
            offboarding_for,
            complete_offboarding_step,
            skip_offboarding_step,
            record_offboarding_final_pay,
            finish_offboarding,
            propose_schedule,
            confirm_schedule,
            decline_schedule,
            list_schedule_proposals,
            create_offer,
            export_job_board_feed,
            export_candidate_packet,
            psych_provider_config,
            save_psych_provider_config,
            create_candidate_interview,
            approve_candidate_interview,
            send_candidate_interview,
            list_candidate_interviews,
            mark_candidate_interview_reviewed,
            messaging_config,
            save_messaging_config,
            list_messaging_outbox,
            retry_messaging_outbox,
            dispatch_messaging_outbox,
            send_candidate_message_messaging,
            approve_offer,
            send_offer,
            generate_offer_letter,
            sign_and_accept_offer,
            onboard_accepted_offer,
            decline_offer,
            list_offers,
            draft_message,
            autofill_candidate_profile,
            draft_dck_reminder,
            attendance_portal_config,
            save_attendance_portal_config,
            portal_server_status,
            set_employee_portal_pin,
            revoke_employee_portal_credential,
            employee_portal_status,
            list_portal_punches,
            approve_portal_punch,
            reject_portal_punch,
            list_complaints,
            complaint_detail,
            reply_complaint,
            email_config,
            save_email_config,
            send_test_email,
            send_candidate_message_email,
            list_email_outbox,
            retry_email_outbox,
            dispatch_email_outbox,
            list_message_templates,
            save_message_template,
            delete_message_template,
            queue_message,
            mark_message_sent,
            cancel_message,
            record_inbound_reply,
            list_messages,
            generate_feedback,
            feedback_for,
            seed_retention_policies,
            list_retention_policies,
            create_retention_policy,
            update_retention_policy,
            create_retention_hold,
            release_retention_hold,
            list_retention_holds,
            retention_sweep,
            purge_retention,
            employee_retention_preview,
            anonymize_employee,
            archive_and_anonymize_employee,
            verify_employee_archive,
            employee_archives,
            create_erasure_request,
            grant_consent,
            withdraw_consent,
            consent_for,
            approve_erasure,
            reject_erasure,
            execute_erasure,
            list_erasure_requests,
            effect_status,
            retry_dead_letter_effect,
            erasure_blockers,
            report_breach,
            contain_breach,
            mark_breach_notified,
            close_breach,
            list_breaches,
            create_document_request,
            list_document_requests,
            attach_document_request,
            verify_document_request,
            reject_document_request,
            leave_balances,
            leave_calendar,
            list_operators,
            create_operator,
            set_operator_role,
            disable_operator,
            enable_operator,
            remove_operator_vault_wrap,
            rate_tables,
            upsert_rate_table,
            verify_rate_table,
            set_leave_entitlement,
            leave_workdays,
            record_leave,
            decide_leave,
            cancel_leave,
            seed_demo_rate_tables,
            statutory_reviews,
            rate_table_review_status,
            thr_policy_review_status,
            record_statutory_review,
            export_statutory_packet,
            export_annual_reconciliation,
            set_compensation,
            list_compensations,
            compensation_for,
            compute_payroll_from_preview,
            payroll_preview,
            payroll_preview_drafts,
            save_payroll_preview_drafts,
            payroll_period_info,
            set_thr_policy,
            set_thr_pph21_policy,
            create_loan,
            loans,
            close_loan,
            annual_tax_reconciliation,
            resolve_payroll_anomaly,
            resolve_payroll_anomaly_bulk,
            approve_payroll,
            supersede_payroll,
            export_payroll,
            cancel_operation,
            payroll_run_summaries_page,
            payroll_run,
            payslip,
            payslips_bulk,
            export_payslips_html,
            create_shift,
            import_attendance_csv,
            import_attendance_file,
            list_shifts,
            record_checkin,
            attendance_summary,
            company_report,
            org_tree,
            set_job_status,
            advance_application,
            message_mailto,
            interview_ics,
            employee,
            employee_file,
            rank_applications,
            payroll_readiness,
            attendance_findings,
            list_checkins,
            update_checkin,
            delete_checkin,
            document_health,
            daily_briefing,
            reminders,
            notifications,
            mark_notification_read,
            dismiss_notification,
            outbox_pending,
            audit_verify,
            audit_anchor_status,
            inspect_audit_anchor,
            repair_audit_anchor,
            reanchor_audit_chain,
            export_diagnostics,
            audit_recent_filtered,
            export_audit,
            upload_document,
            delete_document,
            replace_document,
            list_documents,
            search_documents,
            read_document,
            read_document_raw,
            verify_document,
            search,
            backup_set,
        ])
        .run(tauri::generate_context!())
        .expect("error while running HRAgents Desktop");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unlocked_state() -> AppStateInner {
        let mut service = AppService::open_in_memory().unwrap();
        service
            .setup_first_run(SetupInput {
                company_name: "Nusantara Labs".into(),
                operator_name: "Rina".into(),
                username: "rina".into(),
                password: "correct horse battery staple".into(),
            })
            .unwrap();
        AppStateInner {
            service: Arc::new(Mutex::new(Some(service))),
            data_dir: PathBuf::from("."),
            db_path: PathBuf::from(":memory:"),
            mode: Mutex::new(AppMode::Unlocked),
            locked: Mutex::new(None),
            company: Mutex::new(Some("Nusantara Labs".into())),
            app_handle: OnceLock::new(),
            last_activity: Mutex::new(Instant::now()),
            idle_limit_minutes: AtomicU64::new(15),
            pending_legacy_import: Mutex::new(None),
            database_key: Mutex::new(None),
            read_store: Mutex::new(None),
            operations: Mutex::new(std::collections::HashMap::new()),
            restore_interrupted: Mutex::new(None),
            approved_paths: Mutex::new(std::collections::HashSet::new()),
            portal: Mutex::new(portal_commands::PortalManagerState::new()),
        }
    }

    #[test]
    fn export_and_agent_errors_are_redacted_before_the_renderer() {
        let export: CommandError =
            AppError::Export("write C:\\Users\\rina\\secret\\file.json: hash abc".into()).into();
        assert_eq!(export.code, "E_EXPORT");
        assert!(!export.message.contains("secret"), "{}", export.message);
        assert!(!export.message.contains("hash abc"), "{}", export.message);

        let agent: CommandError =
            AppError::Agent("provider at https://example.invalid failed".into()).into();
        assert_eq!(agent.code, "E_AGENT");
        assert!(
            !agent.message.contains("example.invalid"),
            "{}",
            agent.message
        );
    }

    #[test]
    fn lock_clears_approved_paths_and_pending_legacy_import() {
        let state = unlocked_state();
        state
            .approved_paths
            .lock()
            .unwrap()
            .insert(PathBuf::from("C:\\approved\\file.xlsx"));
        *state.pending_legacy_import.lock().unwrap() =
            Some(PathBuf::from("C:\\approved\\legacy.json"));

        state.lock_now("manual").unwrap();

        assert!(state.approved_paths.lock().unwrap().is_empty());
        assert!(state.pending_legacy_import.lock().unwrap().is_none());
    }

    #[test]
    fn lock_succeeds_when_the_audit_receipt_fails() {
        let state = unlocked_state();
        {
            let slot = state.service.lock().unwrap();
            slot.as_ref()
                .unwrap()
                .store()
                .execute_batch(
                    "CREATE TRIGGER audit_abort_lock BEFORE INSERT ON audit_log
                     WHEN NEW.action = 'session.lock'
                     BEGIN
                       SELECT RAISE(ABORT, 'audit unavailable');
                     END;",
                )
                .unwrap();
        }

        state.lock_now("manual").unwrap();

        assert_eq!(state.mode(), AppMode::Locked);
        assert!(state.locked_session().is_some());
        assert!(state.service.lock().unwrap().is_none());
    }

    #[test]
    fn lock_without_a_session_returns_to_login() {
        let state = unlocked_state();
        state
            .service
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .logout()
            .unwrap();

        state.lock_now("manual").unwrap();

        assert_eq!(state.mode(), AppMode::Login);
        assert!(state.locked_session().is_none());
        assert!(state.service.lock().unwrap().is_none());
    }

    fn temp_data_dir(test_name: &str) -> PathBuf {
        let unique = format!(
            "hragents-test-{test_name}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        dir.join("data")
    }

    #[test]
    fn approved_paths_are_single_use_and_unapproved_paths_refused() {
        let state = unlocked_state();
        let dir = temp_data_dir("approved-paths");
        let file = dir.join("export.xlsx");
        std::fs::write(&file, b"x").unwrap();

        // Never approved: refused.
        let refused = state.take_approved_path(&file.to_string_lossy());
        assert_eq!(refused.unwrap_err().code, "E_PATH_NOT_CHOSEN");

        let approved = state.approve_path(&file).unwrap();
        assert_eq!(
            state.take_approved_path(&file.to_string_lossy()).unwrap(),
            approved
        );
        // Single-use: the second spend of the same approval fails.
        let second = state.take_approved_path(&file.to_string_lossy());
        assert_eq!(second.unwrap_err().code, "E_PATH_NOT_CHOSEN");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn restore_sibling_validation_refuses_planted_paths() {
        let data_dir = temp_data_dir("restore-sibling");
        let parent = data_dir.parent().unwrap();

        // Well-formed staging sibling in the same parent: accepted.
        let staging = parent.join("data-restore-12345");
        std::fs::create_dir_all(&staging).unwrap();
        assert_eq!(
            validated_restore_sibling(&data_dir, &staging.to_string_lossy(), false),
            Some(staging.clone())
        );
        // Well-formed snapshot sibling: accepted for snapshot=true.
        let snapshot = parent.join("data-pre-restore-12345");
        std::fs::create_dir_all(&snapshot).unwrap();
        assert_eq!(
            validated_restore_sibling(&data_dir, &snapshot.to_string_lossy(), true),
            Some(snapshot)
        );
        // Wrong naming pattern: refused even inside the parent.
        let stray = parent.join("unrelated-dir");
        std::fs::create_dir_all(&stray).unwrap();
        assert_eq!(
            validated_restore_sibling(&data_dir, &stray.to_string_lossy(), false),
            None
        );
        // Right name, wrong parent (aimed outside the install sibling):
        // refused — this is the planted-journal deletion guard.
        let outside = std::env::temp_dir().join("data-restore-evil");
        std::fs::create_dir_all(&outside).unwrap();
        assert_eq!(
            validated_restore_sibling(&data_dir, &outside.to_string_lossy(), false),
            None
        );
        // Snapshot name does not pass as staging and vice versa.
        assert_eq!(
            validated_restore_sibling(&data_dir, &staging.to_string_lossy(), true),
            None
        );
        let _ = std::fs::remove_dir_all(parent);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn restore_journal_discovery_is_scoped_to_this_install() {
        let data_dir = temp_data_dir("journal-discovery");
        let parent = data_dir.parent().unwrap();
        let mine = parent.join("data-restore-111.journal.json");
        let other = parent.join("other-restore-222.journal.json");
        let not_journal = parent.join("data-restore-333.txt");
        for path in [&mine, &other, &not_journal] {
            std::fs::write(path, b"{}").unwrap();
        }
        let found = find_restore_journals(&data_dir);
        assert_eq!(found, vec![mine]);
        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn manifest_verification_and_journal_lookup() {
        let data_dir = temp_data_dir("manifest-verify");
        let parent = data_dir.parent().unwrap();
        std::fs::create_dir_all(data_dir.join("documents")).unwrap();
        std::fs::write(data_dir.join("hragents.db"), b"db-bytes").unwrap();
        std::fs::write(data_dir.join("documents").join("cv.txt"), b"cv-bytes").unwrap();
        let manifest = serde_json::json!({
            "schema_version": 25,
            "audit_entries": 7,
            "documents": 1,
            "files": {
                "hragents.db": sha256_file(&data_dir.join("hragents.db")).unwrap(),
                "documents/cv.txt": sha256_file(&data_dir.join("documents").join("cv.txt")).unwrap(),
            },
        });
        assert!(manifest_matches_live_tree(&data_dir, &manifest));
        // Tampered member fails verification.
        std::fs::write(data_dir.join("documents").join("cv.txt"), b"tampered").unwrap();
        assert!(!manifest_matches_live_tree(&data_dir, &manifest));
        std::fs::write(data_dir.join("documents").join("cv.txt"), b"cv-bytes").unwrap();

        // Journal lookup is scoped to the recorded snapshot path.
        let snapshot = parent.join("data-pre-restore-999");
        let journal = parent.join("data-restore-999.journal.json");
        std::fs::write(
            &journal,
            serde_json::json!({
                "version": 1,
                "staging": parent.join("data-restore-999").display().to_string(),
                "snapshot": snapshot.display().to_string(),
                "manifest": manifest,
            })
            .to_string(),
        )
        .unwrap();
        let found = journal_manifest_for_snapshot(&data_dir, &snapshot).expect("manifest");
        assert_eq!(found["schema_version"], 25);
        assert!(journal_manifest_for_snapshot(&data_dir, &parent.join("nope")).is_none());
        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn idle_guard_uses_the_threshold_and_resets_on_activity() {
        let state = unlocked_state();
        state.idle_limit_minutes.store(15, Ordering::Relaxed);
        *state.last_activity.lock().unwrap() = Instant::now() - Duration::from_secs(16 * 60);
        assert!(state.should_idle_lock());

        state.touch();
        assert!(!state.should_idle_lock());

        state.set_mode(AppMode::Locked);
        *state.last_activity.lock().unwrap() = Instant::now() - Duration::from_secs(16 * 60);
        assert!(!state.should_idle_lock());
    }
}
