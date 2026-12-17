//! In-process background job scheduler for the single-operator desktop.
//!
//! There is no external queue: one Tokio task owns [`tokio::time`] intervals
//! (retention sweep, offer sweep, reminders, outbox, backup + audit
//! verification) and drives a [`JobBackend`]. Job bodies are synchronous and
//! potentially slow (full backups, audit verification), so each one runs via
//! `spawn_blocking` — never on the async scheduler task. A failing job is
//! logged and the loop continues; signalling `true` on the shutdown channel
//! (see [`shutdown_trigger`]) stops the loop without waiting for an
//! in-flight job (jobs are idempotent and serialized by the backend lock).
//!
//! [`AppService`] is adapted via [`JobBackend`] rather than shared directly, so
//! the Tauri command layer keeps exclusive ownership of its instance and hands
//! the scheduler whatever backend it chooses (usually a second handle behind
//! `Arc<tokio::sync::Mutex<..>>`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hragents_core::time::BusinessDate;

use super::AppService;

/// Destination-agnostic background work. Returning `Err` logs the failure and
/// the loop carries on with the next tick; nothing here is allowed to panic.
pub trait JobBackend: Send {
    /// Compute retention-due items; returns how many are due.
    fn run_retention_sweep(&mut self) -> Result<usize, String>;
    /// Expire past-due offers; returns how many were expired.
    fn run_offer_sweep(&mut self) -> Result<usize, String>;
    /// Write a backup without a caller-chosen destination; the scheduler
    /// routes through [`JobBackend::run_backup_to`] when it has a directory.
    fn run_backup(&mut self) -> Result<u64, String>;
    /// Verify the audit hash chain; returns the entry count.
    fn verify_audit(&self) -> Result<usize, String>;
    /// Write a backup to `dest`. The default delegates to [`JobBackend::run_backup`];
    /// the scheduler always prefers this method when `backup_dir` is set.
    fn run_backup_to(&mut self, dest: &Path) -> Result<u64, String> {
        let _ = dest;
        self.run_backup()
    }
    /// Compute due reminders; returns how many are due. Read-only.
    fn run_reminders(&mut self) -> Result<usize, String>;
    /// Report queued outbound messages waiting for manual send; returns count.
    /// Dispatch itself needs a configured transport, so the sweep never sends.
    fn run_outbox(&mut self) -> Result<usize, String>;
    /// Drain queued post-commit effects (document blob deletions);
    /// returns how many completed. Default: nothing to do.
    fn run_effect_drain(&mut self) -> Result<usize, String> {
        Ok(0)
    }
}

impl JobBackend for AppService {
    fn run_retention_sweep(&mut self) -> Result<usize, String> {
        self.retention_sweep(BusinessDate::today())
            .map(|due| due.len())
            .map_err(|error| error.to_string())
    }

    fn run_offer_sweep(&mut self) -> Result<usize, String> {
        // Hourly housekeeping tick: expire offers and past-due approvals.
        // Expiry receipts name the scheduler job, not the signed-in
        // operator: the job decided, no human did.
        let actor = hragents_core::audit::AuditActor::system("scheduler");
        let today = BusinessDate::today();
        let offers = self
            .sweep_expired_offers_with_actor(today, &actor)
            .map_err(|error| error.to_string())?;
        let approvals = self
            .sweep_expired_approvals_with_actor(today, &actor)
            .map_err(|error| error.to_string())?;
        Ok(offers + approvals)
    }

    fn run_backup(&mut self) -> Result<u64, String> {
        Err("backup directory is not configured".to_owned())
    }

    fn run_backup_to(&mut self, dest: &Path) -> Result<u64, String> {
        // Full backup SET (database + documents + vault), never the
        // DB-only copy: a bare .db is unrestorable on a clean machine.
        self.backup_set_system(dest)
            .map_err(|error| error.to_string())
    }

    fn run_reminders(&mut self) -> Result<usize, String> {
        self.sync_notifications().map_err(|error| error.to_string())
    }

    fn run_effect_drain(&mut self) -> Result<usize, String> {
        self.drain_pending_effects(hragents_core::time::UtcInstant::now())
            .map_err(|error| error.to_string())
    }

    fn run_outbox(&mut self) -> Result<usize, String> {
        self.outbox_pending()
            .map(|items| items.len())
            .map_err(|error| error.to_string())
    }

    fn verify_audit(&self) -> Result<usize, String> {
        // Routine daily check: anchor-trusted tail verification.
        self.audit_verify_fast()
            .map(|(verification, _through)| verification.entries)
            .map_err(|error| error.to_string())
    }
}

/// How often each background job runs, plus where automatic backups go.
#[derive(Debug, Clone)]
pub struct SchedulerConfig {
    /// Seconds between retention sweeps.
    pub retention_interval_secs: u64,
    /// Seconds between expired-offer sweeps.
    pub offer_sweep_interval_secs: u64,
    /// Seconds between backup ticks.
    pub backup_interval_secs: u64,
    /// Seconds between reminder computations.
    pub reminder_interval_secs: u64,
    /// Seconds between outbox sweeps.
    pub outbox_interval_secs: u64,
    /// When `None`, the backup job (file write) is skipped.
    pub backup_dir: Option<PathBuf>,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            retention_interval_secs: 6 * 60 * 60,
            offer_sweep_interval_secs: 60 * 60,
            backup_interval_secs: 24 * 60 * 60,
            reminder_interval_secs: 15 * 60,
            outbox_interval_secs: 5 * 60,
            backup_dir: None,
        }
    }
}

/// A zero interval selects a 10 ms test tick so unit tests can observe the
/// loop without waiting out production intervals. Production configs use the
/// [`SchedulerConfig::default`] values (hours), never zero.
fn interval_duration(secs: u64) -> Duration {
    if secs == 0 {
        Duration::from_millis(10)
    } else {
        Duration::from_secs(secs)
    }
}

fn backup_path(dir: &Path) -> PathBuf {
    // Unique per attempt (see desktop auto_backup_path): a date-only
    // name collides with the orphan of a crashed earlier attempt.
    dir.join(format!(
        "hragents-auto-{}-{}.hrbackup",
        BusinessDate::today(),
        &uuid::Uuid::new_v4().simple().to_string()[..6]
    ))
}

/// Build the shutdown channel. The scheduler stops once `true` is sent (or
/// all senders are dropped).
pub fn shutdown_trigger() -> (
    tokio::sync::watch::Sender<bool>,
    tokio::sync::watch::Receiver<bool>,
) {
    tokio::sync::watch::channel(false)
}

/// Handle for the spawned scheduler task. The worker runs detached; dropping
/// this handle does not stop it — send `true` on the shutdown channel.
pub struct Scheduler {
    config: SchedulerConfig,
    shutdown: tokio::sync::watch::Receiver<bool>,
}

impl Scheduler {
    /// Spawn the background loop driving `backend`. Each job runs on a
    /// blocking thread when its interval ticks; failures are logged and
    /// never break the loop.
    pub fn spawn(
        backend: Arc<tokio::sync::Mutex<dyn JobBackend>>,
        config: SchedulerConfig,
        shutdown: tokio::sync::watch::Receiver<bool>,
    ) -> Self {
        let worker_backend = Arc::clone(&backend);
        let worker_config = config.clone();
        let mut worker_shutdown = shutdown.clone();
        tokio::spawn(async move {
            run_loop(worker_backend, &worker_config, &mut worker_shutdown).await;
        });
        Self { config, shutdown }
    }

    /// The config this scheduler was spawned with.
    pub fn config(&self) -> &SchedulerConfig {
        &self.config
    }

    /// Returns true once the shutdown channel has flipped to `true`.
    pub fn is_shutdown(&self) -> bool {
        *self.shutdown.borrow()
    }
}

async fn run_loop(
    backend: Arc<tokio::sync::Mutex<dyn JobBackend>>,
    config: &SchedulerConfig,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) {
    let mut retention = tokio::time::interval(interval_duration(config.retention_interval_secs));
    let mut offers = tokio::time::interval(interval_duration(config.offer_sweep_interval_secs));
    let mut backup = tokio::time::interval(interval_duration(config.backup_interval_secs));
    let mut reminders = tokio::time::interval(interval_duration(config.reminder_interval_secs));
    let mut outbox = tokio::time::interval(interval_duration(config.outbox_interval_secs));
    for tick in [
        &mut retention,
        &mut offers,
        &mut backup,
        &mut reminders,
        &mut outbox,
    ] {
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    }
    // Catch-up split: `interval` ticks immediately on creation. Cheap
    // sweeps (retention, offers, reminders, outbox) keep that first tick so
    // work left overdue by downtime runs at startup instead of waiting out
    // a full interval (hours) — they still serialize on the backend lock
    // and run on blocking threads, never concurrently. Only the expensive
    // backup job (full backup set + audit verify) consumes its first tick,
    // deferring it a full interval past startup.
    backup.tick().await;
    // One in-flight gate per job kind: a tick that finds its previous run
    // still executing skips (like `MissedTickBehavior::Skip`) instead of
    // queueing unbounded blocking jobs behind a stuck one.
    let retention_in_flight = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let offers_in_flight = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reminders_in_flight = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let outbox_in_flight = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let backup_in_flight = Arc::new(std::sync::atomic::AtomicBool::new(false));
    loop {
        tokio::select! {
            result = shutdown.changed() => {
                if result.is_err() || *shutdown.borrow_and_update() {
                    break;
                }
            }
            _ = retention.tick() => {
                spawn_job(Arc::clone(&backend), "retention_sweep", Arc::clone(&retention_in_flight), |backend| {
                    match backend.run_retention_sweep() {
                        Ok(due) => hragents_core::logging::info(
                            "scheduler",
                            &format!("retention_sweep: {due} due"),
                        ),
                        Err(error) => hragents_core::logging::error(
                            "scheduler",
                            &format!("retention_sweep failed: {error}"),
                        ),
                    }
                });
            }
            _ = offers.tick() => {
                spawn_job(Arc::clone(&backend), "offer_sweep", Arc::clone(&offers_in_flight), |backend| {
                    match backend.run_offer_sweep() {
                        Ok(expired) => hragents_core::logging::info(
                            "scheduler",
                            &format!("offer_sweep: {expired} expired"),
                        ),
                        Err(error) => hragents_core::logging::error(
                            "scheduler",
                            &format!("offer_sweep failed: {error}"),
                        ),
                    }
                    // Post-commit effects (erased-document blob deletion) drain
                    // hourly too, not only at sign-in/erasure time.
                    match backend.run_effect_drain() {
                        Ok(done) if done > 0 => hragents_core::logging::info(
                            "scheduler",
                            &format!("effect_drain: {done} completed"),
                        ),
                        Ok(_) => {}
                        Err(error) => hragents_core::logging::error(
                            "scheduler",
                            &format!("effect_drain failed: {error}"),
                        ),
                    }
                });
            }
            _ = reminders.tick() => {
                spawn_job(Arc::clone(&backend), "reminders", Arc::clone(&reminders_in_flight), |backend| {
                    match backend.run_reminders() {
                        Ok(due) => hragents_core::logging::info(
                            "scheduler",
                            &format!("reminders: {due} due"),
                        ),
                        Err(error) => hragents_core::logging::error(
                            "scheduler",
                            &format!("reminders failed: {error}"),
                        ),
                    }
                });
            }
            _ = outbox.tick() => {
                spawn_job(Arc::clone(&backend), "outbox", Arc::clone(&outbox_in_flight), |backend| {
                    match backend.run_outbox() {
                        Ok(pending) => hragents_core::logging::info(
                            "scheduler",
                            &format!("outbox: {pending} waiting for manual send"),
                        ),
                        Err(error) => hragents_core::logging::error(
                            "scheduler",
                            &format!("outbox failed: {error}"),
                        ),
                    }
                });
            }
            _ = backup.tick() => {
                let dir = config.backup_dir.clone();
                spawn_job(Arc::clone(&backend), "backup", Arc::clone(&backup_in_flight), move |backend| {
                    if let Some(dir) = &dir {
                        if let Err(error) = std::fs::create_dir_all(dir) {
                            hragents_core::logging::error(
                                "scheduler",
                                &format!("backup failed: {error}"),
                            );
                        } else {
                            let path = backup_path(dir);
                            match backend.run_backup_to(&path) {
                                Ok(bytes) => hragents_core::logging::info(
                                    "scheduler",
                                    &format!(
                                        "backup: wrote {bytes} bytes to {}",
                                        path.display()
                                    ),
                                ),
                                Err(error) => hragents_core::logging::error(
                                    "scheduler",
                                    &format!("backup failed: {error}"),
                                ),
                            }
                        }
                    } else {
                        hragents_core::logging::warn(
                            "scheduler",
                            "backup skipped: no backup_dir configured",
                        );
                    }
                    match backend.verify_audit() {
                        Ok(entries) => hragents_core::logging::info(
                            "scheduler",
                            &format!("audit_verify: {entries} entries ok"),
                        ),
                        Err(error) => hragents_core::logging::error(
                            "scheduler",
                            &format!("audit_verify failed: {error}"),
                        ),
                    }
                });
            }
        }
    }
}

/// Run one synchronous job body on a blocking-pool thread, off the async
/// scheduler task. The backend lock serializes bodies, so jobs never
/// overlap; `in_flight` additionally makes a tick skip while its previous
/// run is still going instead of queueing behind it. The loop never awaits
/// the job: shutdown (and the next ticks) stay responsive while a backup
/// or audit verify is in flight; a panicking job is logged, not silently
/// dropped.
fn spawn_job<F>(
    backend: Arc<tokio::sync::Mutex<dyn JobBackend>>,
    label: &'static str,
    in_flight: Arc<std::sync::atomic::AtomicBool>,
    job: F,
) where
    F: FnOnce(&mut dyn JobBackend) + Send + 'static,
{
    tokio::spawn(async move {
        if in_flight.swap(true, std::sync::atomic::Ordering::SeqCst) {
            hragents_core::logging::warn(
                "scheduler",
                &format!("{label} skipped: previous run still in flight"),
            );
            return;
        }
        match tokio::task::spawn_blocking(move || {
            let mut guard = backend.blocking_lock();
            job(&mut *guard);
        })
        .await
        {
            Ok(()) => {}
            Err(error) => {
                hragents_core::logging::error("scheduler", &format!("{label} panicked: {error}"))
            }
        }
        in_flight.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type BlockGate = Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>;

    struct FakeBackend {
        retention_calls: Arc<AtomicUsize>,
        offer_calls: Arc<AtomicUsize>,
        backup_calls: Arc<AtomicUsize>,
        verify_calls: Arc<AtomicUsize>,
        reminder_calls: Arc<AtomicUsize>,
        outbox_calls: Arc<AtomicUsize>,
        retention_failures: AtomicUsize,
        job_threads: Arc<std::sync::Mutex<Vec<std::thread::ThreadId>>>,
        block_gate: Option<BlockGate>,
    }

    impl FakeBackend {
        fn new() -> Self {
            Self {
                retention_calls: Arc::new(AtomicUsize::new(0)),
                offer_calls: Arc::new(AtomicUsize::new(0)),
                backup_calls: Arc::new(AtomicUsize::new(0)),
                verify_calls: Arc::new(AtomicUsize::new(0)),
                reminder_calls: Arc::new(AtomicUsize::new(0)),
                outbox_calls: Arc::new(AtomicUsize::new(0)),
                retention_failures: AtomicUsize::new(0),
                job_threads: Arc::new(std::sync::Mutex::new(Vec::new())),
                block_gate: None,
            }
        }

        fn new_blocking() -> (Self, BlockGate, Arc<AtomicUsize>) {
            let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
            let mut backend = Self::new();
            let retention_calls = Arc::clone(&backend.retention_calls);
            backend.block_gate = Some(Arc::clone(&gate));
            (backend, gate, retention_calls)
        }

        fn record_thread(&self) {
            if let Ok(mut threads) = self.job_threads.lock() {
                threads.push(std::thread::current().id());
            }
        }

        fn wait_at_gate(&self) {
            if let Some(gate) = &self.block_gate {
                let (released, condvar) = &**gate;
                let mut released = released.lock().unwrap();
                while !*released {
                    released = condvar.wait(released).unwrap();
                }
            }
        }

        fn counts(&self) -> (usize, usize, usize, usize, usize, usize) {
            (
                self.retention_calls.load(Ordering::SeqCst),
                self.offer_calls.load(Ordering::SeqCst),
                self.backup_calls.load(Ordering::SeqCst),
                self.verify_calls.load(Ordering::SeqCst),
                self.reminder_calls.load(Ordering::SeqCst),
                self.outbox_calls.load(Ordering::SeqCst),
            )
        }
    }

    impl JobBackend for FakeBackend {
        fn run_retention_sweep(&mut self) -> Result<usize, String> {
            self.record_thread();
            self.retention_calls.fetch_add(1, Ordering::SeqCst);
            self.wait_at_gate();
            if self.retention_failures.load(Ordering::SeqCst) > 0 {
                self.retention_failures.fetch_sub(1, Ordering::SeqCst);
                return Err("boom".to_owned());
            }
            Ok(0)
        }

        fn run_offer_sweep(&mut self) -> Result<usize, String> {
            self.record_thread();
            self.offer_calls.fetch_add(1, Ordering::SeqCst);
            Ok(0)
        }

        fn run_backup(&mut self) -> Result<u64, String> {
            self.record_thread();
            self.backup_calls.fetch_add(1, Ordering::SeqCst);
            Ok(42)
        }

        fn verify_audit(&self) -> Result<usize, String> {
            self.verify_calls.fetch_add(1, Ordering::SeqCst);
            Ok(7)
        }

        fn run_reminders(&mut self) -> Result<usize, String> {
            self.record_thread();
            self.reminder_calls.fetch_add(1, Ordering::SeqCst);
            Ok(1)
        }

        fn run_outbox(&mut self) -> Result<usize, String> {
            self.record_thread();
            self.outbox_calls.fetch_add(1, Ordering::SeqCst);
            Ok(2)
        }
    }

    fn test_config() -> SchedulerConfig {
        SchedulerConfig {
            retention_interval_secs: 0,
            offer_sweep_interval_secs: 0,
            backup_interval_secs: 0,
            reminder_interval_secs: 0,
            outbox_interval_secs: 0,
            backup_dir: Some(std::env::temp_dir()),
        }
    }

    async fn wait_until(message: &str, mut done: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {message}"));
    }

    #[test]
    fn defaults_use_expected_intervals() {
        let config = SchedulerConfig::default();
        assert_eq!(config.retention_interval_secs, 6 * 60 * 60);
        assert_eq!(config.offer_sweep_interval_secs, 60 * 60);
        assert_eq!(config.backup_interval_secs, 24 * 60 * 60);
        assert_eq!(config.reminder_interval_secs, 15 * 60);
        assert_eq!(config.outbox_interval_secs, 5 * 60);
        assert!(config.backup_dir.is_none());
    }

    #[tokio::test]
    async fn intervals_fire() {
        let backend = Arc::new(tokio::sync::Mutex::new(FakeBackend::new()));
        let counts = Arc::clone(&backend);
        let (_tx, rx) = shutdown_trigger();
        let _scheduler = Scheduler::spawn(backend, test_config(), rx);
        wait_until("all jobs ticking", || {
            let guard = counts.try_lock();
            match guard {
                Ok(backend) => {
                    let (retention, offers, backup, verify, reminders, outbox) = backend.counts();
                    retention >= 2
                        && offers >= 2
                        && backup >= 2
                        && verify >= 1
                        && reminders >= 2
                        && outbox >= 2
                }
                Err(_) => false,
            }
        })
        .await;
    }

    #[tokio::test]
    async fn shutdown_stops_ticks() {
        let backend = Arc::new(tokio::sync::Mutex::new(FakeBackend::new()));
        let counts = Arc::clone(&backend);
        let (tx, rx) = shutdown_trigger();
        let _scheduler = Scheduler::spawn(backend, test_config(), rx);
        wait_until("first ticks", || {
            counts
                .try_lock()
                .is_ok_and(|backend| backend.counts().0 >= 2)
        })
        .await;
        tx.send(true).expect("shutdown receiver alive");
        tokio::time::sleep(Duration::from_millis(50)).await;
        let frozen = counts.lock().await.counts();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(counts.lock().await.counts(), frozen);
    }

    #[tokio::test]
    async fn failing_job_does_not_kill_loop() {
        let backend = Arc::new(tokio::sync::Mutex::new(FakeBackend::new()));
        backend
            .lock()
            .await
            .retention_failures
            .store(1, Ordering::SeqCst);
        let counts = Arc::clone(&backend);
        let (_tx, rx) = shutdown_trigger();
        let _scheduler = Scheduler::spawn(backend, test_config(), rx);
        // The first retention tick fails; later ticks must still run.
        wait_until("retention recovered after failure", || {
            counts
                .try_lock()
                .is_ok_and(|backend| backend.counts().0 >= 3)
        })
        .await;
        wait_until("other jobs kept ticking", || {
            counts.try_lock().is_ok_and(|backend| {
                let (_, offers, backup, _, _, _) = backend.counts();
                offers >= 1 && backup >= 1
            })
        })
        .await;
    }

    #[tokio::test]
    async fn backup_skipped_without_dir() {
        let backend = Arc::new(tokio::sync::Mutex::new(FakeBackend::new()));
        let counts = Arc::clone(&backend);
        let config = SchedulerConfig {
            backup_dir: None,
            ..test_config()
        };
        let (_tx, rx) = shutdown_trigger();
        let _scheduler = Scheduler::spawn(backend, config, rx);
        wait_until("sweeps ticking without backup_dir", || {
            counts.try_lock().is_ok_and(|backend| {
                let (retention, offers, _, _, _, _) = backend.counts();
                retention >= 2 && offers >= 2
            })
        })
        .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let (_, _, backup, verify, _, _) = counts.lock().await.counts();
        assert_eq!(backup, 0);
        assert!(verify >= 1);
    }

    #[tokio::test]
    async fn jobs_run_off_the_async_thread() {
        // `#[tokio::test]` is a current-thread runtime: the scheduler loop
        // runs on this test thread, so any job body recorded here must come
        // from the blocking pool, never the async worker.
        let test_thread = std::thread::current().id();
        let fake = FakeBackend::new();
        let job_threads = Arc::clone(&fake.job_threads);
        let backend = Arc::new(tokio::sync::Mutex::new(fake));
        let (_tx, rx) = shutdown_trigger();
        let _scheduler = Scheduler::spawn(backend, test_config(), rx);
        wait_until("jobs recorded a thread", || {
            job_threads.lock().is_ok_and(|threads| !threads.is_empty())
        })
        .await;
        let recorded = job_threads.lock().unwrap();
        assert!(
            recorded.iter().all(|thread| *thread != test_thread),
            "job bodies must run on blocking threads, got {recorded:?}"
        );
    }

    #[tokio::test]
    async fn shutdown_during_blocked_job_stops_the_loop() {
        let (fake, gate, retention_calls) = FakeBackend::new_blocking();
        let backend = Arc::new(tokio::sync::Mutex::new(fake));
        let config = SchedulerConfig {
            retention_interval_secs: 0,
            offer_sweep_interval_secs: 3600,
            backup_interval_secs: 3600,
            reminder_interval_secs: 3600,
            outbox_interval_secs: 3600,
            backup_dir: None,
        };
        let (tx, rx) = shutdown_trigger();
        let _scheduler = Scheduler::spawn(backend, config, rx);
        wait_until("blocked retention job entered", || {
            retention_calls.load(Ordering::SeqCst) >= 1
        })
        .await;
        tx.send(true).expect("shutdown receiver alive");
        // The loop must notice shutdown while the job is still blocked on
        // the gate; releasing it afterwards must not produce new ticks.
        tokio::time::sleep(Duration::from_millis(100)).await;
        {
            let (released, condvar) = &*gate;
            *released.lock().unwrap() = true;
            condvar.notify_all();
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        let settled = retention_calls.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            retention_calls.load(Ordering::SeqCst),
            settled,
            "no retention ticks may fire after shutdown, even with a 10 ms interval"
        );
        assert_eq!(settled, 1, "the blocked job ran exactly once");
    }
}
