use hragents_core::hiring::{ConsentStatus, Dimension, Evidence, Rubric, RunScores};
use hragents_core::money::Money;
use hragents_core::payroll::{PayrollInput, PayrollKind};
use hragents_core::statutory::{ReviewScope, ReviewSubjectKind};
use hragents_core::time::{BusinessDate, UtcInstant};
use hragents_ipc::{
    AppService, CreateEmployeeInput, EvaluateInput, ImportCandidateInput, RecordLeaveInput,
    RecordStatutoryReviewInput, SetupInput,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("demo") => demo(&args[1..]),
        Some("verify") => verify(&args[1..]),
        Some("backup") => backup(&args[1..]),
        Some("restore") => restore(&args[1..]),
        Some("rewrap") => rewrap(&args[1..]),
        Some("backup-set") => backup_set(&args[1..]),
        Some("import") => import(&args[1..]),
        Some("diag") => diag(&args[1..]),
        Some("bench") => bench(&args[1..]),
        Some("restore-set") => restore_set(&args[1..]),
        Some("restore-snapshot") => restore_snapshot(&args[1..]),
        Some("--version") | Some("-V") => {
            println!("hragents {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            println!("hragents {}", env!("CARGO_PKG_VERSION"));
            println!("usage:");
            println!("  hragents-cli demo [db-path]");
            println!("  hragents-cli verify <db-path> [--key <key> | --key-file <path>]");
            println!(
                "  hragents-cli backup <db-path> <output-path> [--key <key> | --key-file <path>]"
            );
            println!(
                "  hragents-cli restore <backup-path> <db-path> [--force] [--key <key> | --key-file <path>]"
            );
            println!("  hragents-cli bench <db-path> [employees]");
            println!("  hragents-cli backup-set <db-path> <output.hrbackup> [--key <key>]");
            println!(
                "  hragents-cli restore-set <archive.hrbackup> <data-dir> [--key <recovery-key>]"
            );
            println!(
                "  hragents-cli restore-snapshot <snapshot.db> <data-dir> [--key <recovery-key>] [--force]"
            );
            println!(
                "    install a lone pre-migration .db snapshot into a data dir (verified with the recovery key, audit anchor rewritten); then launch the app and finish with Recovery (same key) to rebuild the vault"
            );
            println!("  HRAGENTS_DB=<db> hragents-cli import <export.json> [--commit]");
            println!("    dry-run by default (validates against the target DB, writes no rows);");
            println!("    --commit writes employees then leave, each in one transaction");
            println!("  hragents-cli rewrap <data-dir> --key <recovery-key>");
            println!("    verify the encrypted database, then re-protect the key for this OS user");
            println!("  hragents-cli diag <db-path> [--key <key> | --key-file <path>]");
            println!("    PII-free support bundle: versions, row counts, audit head, integrity");
            println!("    verify-first; refuse to overwrite a newer live DB without --force;");
            println!("    snapshot live DB to <db-path>.pre-restore-<epoch> before swap");
            println!(
                "    encrypted databases need a SQLCipher build: cargo run -p hragents-cli --features sqlcipher"
            );
            Ok(())
        }
    }
}

fn positional(args: &[String], index: usize) -> Result<PathBuf, Box<dyn std::error::Error>> {
    // Flags that take a value (--key/--key-file) must not let their value
    // be counted as a positional argument.
    let mut found = 0usize;
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if arg == "--key" || arg == "--key-file" {
            skip_next = true;
            continue;
        }
        if arg.starts_with("--") {
            continue;
        }
        if found == index {
            return Ok(PathBuf::from(arg));
        }
        found += 1;
    }
    Err(format!("missing argument {}", index + 1).into())
}

fn parse_key(args: &[String]) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--key" => {
                eprintln!(
                    "warning: --key puts the recovery key in shell history and the process list; prefer --key-file"
                );
                return args
                    .get(index + 1)
                    .cloned()
                    .map(Some)
                    .ok_or_else(|| "--key needs a value".into());
            }
            "--key-file" => {
                let path = args.get(index + 1).ok_or("--key-file needs a path")?;
                return Ok(Some(hragents_store::keyfile::read_key(
                    std::path::Path::new(path),
                )?));
            }
            _ => index += 1,
        }
    }
    Ok(None)
}

/// Copy a file and fsync the copy before returning: restore snapshots
/// and staging copies are the only way back from a torn swap, so they
/// must survive power loss, not just process exit.
fn copy_synced(source: &std::path::Path, dest: &std::path::Path) -> std::io::Result<()> {
    std::fs::copy(source, dest)?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(dest)?
        .sync_all()
}

fn write_synced_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Remove `-wal`/`-shm` sidecars of `db`. Call BEFORE an atomic rename
/// swaps a new database in: a stale WAL left beside the swapped file
/// would be replayed over it on next open.
fn remove_db_sidecars(db: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", db.display()));
        if sidecar.exists() {
            std::fs::remove_file(sidecar)?;
        }
    }
    Ok(())
}

fn open_store(
    path: &std::path::Path,
    key: Option<&str>,
) -> Result<hragents_store::Store, Box<dyn std::error::Error>> {
    Ok(match key {
        Some(key) => hragents_store::Store::open_encrypted(path, key)?,
        None => hragents_store::Store::open(path)?,
    })
}

/// Read-only, no-migrate open for inspection commands: `verify`/`diag`
/// must never rewrite (or snapshot) the database they are asked to judge.
fn open_probe_store(
    path: &std::path::Path,
    key: Option<&str>,
) -> Result<hragents_store::Store, Box<dyn std::error::Error>> {
    if hragents_store::keyfile::is_plaintext_sqlite(path)? {
        Ok(hragents_store::Store::open_read_only(path)?)
    } else {
        let key = key.ok_or("encrypted database needs --key <recovery-key>")?;
        Ok(hragents_store::Store::open_read_only_encrypted(path, key)?)
    }
}

const DEMO_PASSWORD: &str = "correct horse battery staple";

fn demo(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let force = args.iter().any(|arg| arg == "--force");
    let path = args
        .iter()
        .find(|arg| !arg.starts_with("--"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("hragents-demo.db"));
    if path.exists() {
        if !force {
            return Err(format!(
                "{} already exists; demo would delete it. Pass --force to overwrite a DEMO database.",
                path.display()
            )
            .into());
        }
        std::fs::remove_file(&path)?;
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(PathBuf::from(format!("{}{suffix}", path.display())));
        }
    }
    let mut service = AppService::open(&path)?;
    let session = service.setup_first_run(SetupInput {
        company_name: "Nusantara Labs".into(),
        operator_name: "Rina".into(),
        username: "rina".into(),
        password: DEMO_PASSWORD.into(),
    })?;
    println!("login: {} ({})", session.display_name, session.role);

    let employee = service.create_employee(CreateEmployeeInput {
        employee_no: "E-001".into(),
        full_name: "Ayu Lestari".into(),
        job_title: "Backend Engineer".into(),
        org_unit: "Product".into(),
        hire_date: BusinessDate::parse("2025-02-01")?,
        email: Some("ayu@example.com".into()),
        phone: Some("+62 812 0000 0000".into()),
        ptkp_status: Some("TK/1".into()),
        dependents: 1,
        jkk_risk_class: Some(1),
        bank_name: Some("BCA".into()),
        bank_account: Some("1234567890".into()),
    })?;
    println!(
        "employee: {} {}",
        employee.full_name,
        employee.id.short_ref()
    );

    let plan = service.start_onboarding(employee.id, None)?;
    service.complete_onboarding_step(employee.id, "contract")?;
    service.complete_onboarding_step(employee.id, "identity")?;
    let plan = service.onboarding_for(employee.id)?.unwrap_or(plan);
    println!(
        "onboarding: {} ({}/{} steps)",
        plan.template_name,
        plan.progress().0,
        plan.progress().1
    );

    let job = service.create_job("Backend Engineer", "Product")?;
    let (candidate, application) = service.import_candidate(ImportCandidateInput {
        full_name: "Budi Santoso".into(),
        email: Some("budi@example.com".into()),
        phone: None,
        source: "LinkedIn".into(),
        headline: Some("Backend engineer, 6 years".into()),
        job_id: job.id,
        consent: ConsentStatus::Granted,
        document: None,
    })?;
    let rubric = Rubric {
        id: "backend-v1".into(),
        name: "Backend Engineer".into(),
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
    };
    let runs = vec![
        RunScores {
            dimension_scores: BTreeMap::from([("skills".into(), 8_500), ("impact".into(), 7_500)]),
        },
        RunScores {
            dimension_scores: BTreeMap::from([("skills".into(), 8_300), ("impact".into(), 7_700)]),
        },
        RunScores {
            dimension_scores: BTreeMap::from([("skills".into(), 8_600), ("impact".into(), 7_400)]),
        },
    ];
    let _ = Evidence {
        dimension: "skills".into(),
        quote: "Built a Rust ingestion pipeline handling 2M events/day".into(),
        source_document_id: hragents_core::ids::DocumentId::new(),
        confidence_bp: 9_000,
        page: Some(2),
    };
    let evaluation = service.evaluate_candidate(EvaluateInput {
        application_id: application.id,
        rubric,
        runs,
        evidence: vec![],
    })?;
    println!(
        "evaluation: {} score {:.1}% sigma {:.1}% policy {:?}",
        candidate.full_name,
        evaluation.evaluation.overall_bp as f64 / 100.0,
        evaluation.evaluation.sigma_bp as f64 / 100.0,
        evaluation.policy
    );
    // The demo candidate scores above the merit floor, so the rejection
    // must go through the signed override flow. This fixture has a single
    // operator, so the service permits the sign-off and flags the
    // self-sign-off in the audit payload instead of passing silently.
    let rejection_reason = "lacks the required on-call experience";
    service.reauth(DEMO_PASSWORD)?;
    match service.request_rejection_override(application.id, rejection_reason)? {
        Some(approval) => {
            service.reauth(DEMO_PASSWORD)?;
            service.decide_approval(
                &approval.id,
                true,
                "demo: reviewed the evidence with the hiring manager",
            )?;
            println!(
                "override: above-floor rejection approved through the signed override flow ({}); single-operator self-sign-off flagged in audit",
                approval.id
            );
        }
        None => println!("override: score is below the merit floor, so no override is needed"),
    }
    service.reauth(DEMO_PASSWORD)?;
    service.reject_candidate(application.id, rejection_reason)?;
    println!("decision: rejected with a named reason and audit receipt");

    let leave_type = service.create_leave_type("Annual leave", 12)?;
    service.set_leave_entitlement(employee.id, leave_type.id, 2026, 12)?;
    let leave = service.record_leave(RecordLeaveInput {
        employee_id: employee.id,
        leave_type_id: leave_type.id,
        start_date: BusinessDate::parse("2026-11-09")?,
        end_date: BusinessDate::parse("2026-11-10")?,
        days_x2: 4,
        reason: "family event".into(),
        half_day_start: false,
        half_day_end: false,
    })?;
    let leave = service.decide_leave(leave.request.id, true, "approved")?;
    println!(
        "leave: {} day(s) approved, {} day(s) remaining",
        leave.request.days_x2 / 2,
        leave.balance.available_x2() / 2
    );

    service.seed_demo_rate_tables(BusinessDate::parse("2026-01-01")?)?;
    // Demo tables are seeded unverified by design. Verify them and record
    // clearly-labelled fixture reviews through the real checker paths so
    // the demo payroll exercises the same gates as production; the
    // reviewer below is a fixture identity, never a real attestation.
    service.reauth(DEMO_PASSWORD)?;
    for table in service.rate_tables()? {
        service.verify_rate_table(
            table.id,
            "demo fixture source: illustrative statutory tables from seed_demo_rate_tables",
        )?;
    }
    service.reauth(DEMO_PASSWORD)?;
    for table in service.rate_tables()? {
        service.record_statutory_review(RecordStatutoryReviewInput {
            subject_kind: ReviewSubjectKind::RateTable,
            subject_id: table.id.to_string(),
            scope: ReviewScope::RateTable,
            reviewer_name: "Demo fixture — not a real attestation".into(),
            reviewer_firm: Some("HRAgents CLI demo".into()),
            reviewer_reference: "DEMO-STATUTORY-FIXTURE".into(),
            reviewed_on: BusinessDate::today(),
            note: Some(
                "CLI demo fixture only; never a production approval. A named accountant must \
                 review real tables."
                    .into(),
            ),
        })?;
    }
    println!(
        "payroll rates: demo tables verified; fixture statutory reviews recorded (not a real attestation)"
    );
    let mut input = PayrollInput::new(
        employee.id,
        employee.full_name.clone(),
        Money::from_rupiah(10_000_000)?,
    );
    input.fixed_allowances = Money::from_rupiah(2_000_000)?;
    input.service_months = 30;
    let payroll = service.compute_payroll(
        PayrollKind::Monthly,
        BusinessDate::parse("2026-11-01")?,
        vec![input],
    )?;
    println!(
        "payroll: {} employee(s), gross {}, net {}, blocking {}",
        payroll.run.totals.employees,
        payroll.run.totals.gross,
        payroll.run.totals.net,
        payroll.blocking
    );
    service.reauth(DEMO_PASSWORD)?;
    let approved = service.approve_payroll(payroll.run.id)?;
    println!(
        "payroll sign-off: {} at {}",
        approved.status_as_str(),
        approved
            .approved_at
            .map(|instant| instant.to_string())
            .unwrap_or_default()
    );

    let verification = service.audit_verify()?;
    println!(
        "audit: {} entries, head {}",
        verification.entries,
        &verification.head_hash.unwrap_or_default()[..12]
    );
    let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let backup = dir.join("hragents-demo-backup.db");
    let size = service.backup(&backup)?;
    println!("backup: {} bytes at {}", size, backup.display());
    let hits = service.search("Ayu")?;
    println!("search: {} hit(s) for 'Ayu'", hits.hits.len());
    println!("demo complete");
    Ok(())
}

fn verify(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let path = positional(args, 0)?;
    let key = parse_key(args)?;
    let store = open_probe_store(&path, key.as_deref())?;
    let verification = store.verify_audit()?;
    println!(
        "ok: {} audit entries, head {}",
        verification.entries,
        verification.head_hash.unwrap_or_else(|| "(empty)".into())
    );
    println!("integrity: {}", store.integrity_check()?);
    println!(
        "encrypted: {}",
        if store.is_encrypted() { "yes" } else { "no" }
    );
    Ok(())
}

/// PII-free diagnostic bundle for the support channel (pilot entry E6).
///
/// Only versions, row counts, the audit head hash, and integrity status cross
/// the support boundary — never names, emails, payloads, documents, or keys.
/// The operator pastes this into the support channel instead of the database.
fn diag(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let path = positional(args, 0)?;
    let key = parse_key(args)?;
    let store = open_probe_store(&path, key.as_deref())?;
    let bundle = hragents_ipc::AppService::diagnostic_bundle(&store)?;
    println!("{}", serde_json::to_string_pretty(&bundle)?);
    Ok(())
}

fn backup(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let path = positional(args, 0)?;
    let output = positional(args, 1)?;
    let key = parse_key(args)?;
    let store = open_store(&path, key.as_deref())?;
    let size = match key.as_deref() {
        Some(key) if !store.is_encrypted() => store.backup_to_key(&output, key)?,
        _ => store.backup_to(&output)?,
    };
    println!("backup: {size} bytes at {}", output.display());
    Ok(())
}

fn bench(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use std::hint::black_box;
    use std::time::Instant;

    let db = positional(args, 0)?;
    let employees: usize = match positional(args, 1) {
        Ok(value) => value.to_string_lossy().parse()?,
        Err(_) => 1000,
    };
    if db.exists() {
        return Err("bench refuses an existing database; choose a new path".into());
    }
    // The benchmark key stays in memory only: writing `hragents.key` into
    // the target directory could overwrite a real installation's key.
    let key = hragents_store::keyfile::generate_key()?;
    let started = Instant::now();
    let mut service = AppService::open_encrypted(&db, &key)?;
    service.setup_first_run(SetupInput {
        company_name: "Benchmark HR".into(),
        operator_name: "Bench Operator".into(),
        username: "bench".into(),
        password: "correct horse battery staple".into(),
    })?;
    for index in 0..employees {
        service.create_employee(CreateEmployeeInput {
            employee_no: format!("E-{index:05}"),
            full_name: format!("Employee {index:05}"),
            job_title: if index % 3 == 0 {
                "Engineer".into()
            } else {
                "Analyst".into()
            },
            org_unit: if index % 2 == 0 {
                "Product".into()
            } else {
                "Operations".into()
            },
            hire_date: BusinessDate::parse("2024-01-15")?,
            email: Some(format!("employee{index}@example.test")),
            phone: None,
            ptkp_status: Some("TK/1".into()),
            dependents: (index % 4) as u8,
            jkk_risk_class: Some(((index % 5) + 1) as u8),
            bank_name: None,
            bank_account: None,
        })?;
    }
    println!(
        "seeded {employees} employees in {:.0} ms (encrypted)",
        started.elapsed().as_secs_f64() * 1000.0
    );

    fn median_ms(mut run: impl FnMut(), iterations: usize) -> f64 {
        run();
        let mut samples = Vec::with_capacity(iterations);
        for _ in 0..iterations {
            let started = Instant::now();
            run();
            samples.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(|left, right| left.total_cmp(right));
        samples[samples.len() / 2]
    }

    println!(
        "today:       {:.2} ms",
        median_ms(
            || {
                black_box(service.today().unwrap());
            },
            7
        )
    );
    println!(
        "reminders:   {:.2} ms",
        median_ms(
            || {
                black_box(service.reminders().unwrap());
            },
            7
        )
    );
    println!(
        "search:      {:.2} ms",
        median_ms(
            || {
                black_box(service.search("Employee 00500").unwrap());
            },
            7
        )
    );
    println!(
        "employees:   {:.2} ms",
        median_ms(
            || {
                black_box(service.list_employees().unwrap());
            },
            7
        )
    );
    println!(
        "payroll runs:{:.2} ms",
        median_ms(
            || {
                black_box(service.payroll_runs().unwrap());
            },
            7
        )
    );
    Ok(())
}

fn import(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let file = positional(args, 0)?;
    let commit = args.iter().any(|arg| arg == "--commit");
    let db = std::env::var("HRAGENTS_DB")
        .map(PathBuf::from)
        .map_err(|_| "import needs HRAGENTS_DB set to the target database")?;
    let data_dir = db.parent().unwrap_or_else(|| Path::new("."));
    let key = match parse_key(args)? {
        Some(key) => key,
        // Same rule as the desktop shell: create the install key when the
        // database is new or plaintext, fail closed otherwise.
        None if commit => hragents_store::keyfile::unlock_key_for(data_dir, &db)?,
        None => {
            // Dry-run must not create install state as a side effect:
            // require an existing install key file (or explicit --key-file).
            if !db.exists() {
                return Err(format!(
                    "dry-run target {} does not exist; a preview creates nothing (pass --commit to bootstrap)",
                    db.display()
                )
                .into());
            }
            let key_path = hragents_store::keyfile::key_path(data_dir);
            if !key_path.exists() {
                return Err(
                    "dry-run needs --key-file (or an existing install key); refusing to create one for a preview"
                        .into(),
                );
            }
            hragents_store::keyfile::read_key(&key_path)?
        }
    };
    let mut store = open_store(&db, Some(&key))?;
    if commit {
        let outcome = hragents_ipc::import::commit(
            &mut store,
            &file,
            &file.display().to_string(),
            &hragents_core::audit::AuditActor::system("hragents-cli-import"),
        )?;
        print_import_outcome(&outcome);
    } else {
        let outcome = hragents_ipc::import::dry_run(&store, &file)?;
        print_import_outcome(&outcome);
    }
    Ok(())
}

fn print_import_outcome(outcome: &hragents_ipc::import::ImportOutcome) {
    let mode = if outcome.committed {
        "committed"
    } else if outcome.already_imported {
        "already imported, no changes"
    } else {
        "dry-run"
    };
    println!("import {} ({mode})", outcome.source_hash);
    for table in &outcome.tables {
        println!(
            "  {}: {} rows, {} inserted, {} skipped",
            table.table, table.rows, table.inserted, table.skipped
        );
        for error in &table.errors {
            println!("    error: {error}");
        }
    }
    for skipped in &outcome.skipped_tables {
        println!(
            "  {}: {} rows (unsupported table — not imported)",
            skipped.table, skipped.rows
        );
    }
    if outcome.already_imported {
        println!("  already imported: no changes");
    }
    if outcome.managers_unresolved > 0 {
        println!("  managers unresolved: {}", outcome.managers_unresolved);
    }
}

fn backup_set(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let db = positional(args, 0)?;
    let output = positional(args, 1)?;
    let key = parse_key(args)?;
    let store = open_store(&db, key.as_deref())?;
    store.checkpoint()?;
    drop(store);
    let data_dir = db.parent().unwrap_or_else(|| Path::new("."));
    let size = hragents_ipc::backup_set::create(
        &output,
        &db,
        &data_dir.join("documents"),
        Some(&data_dir.join("hragents.key")),
        Some(&data_dir.join(hragents_store::keyvault::KEYS_FILE_NAME)),
        key.as_deref(),
    )?;
    println!("backup set: {size} bytes at {}", output.display());
    Ok(())
}

/// Journal for an in-flight `restore-set`: written (synced) before the
/// live tree is renamed aside, removed only after the restore or its
/// rollback completes. A crash in between otherwise leaves `dest`
/// missing and the snapshot discoverable only by scanning the parent
/// directory for epoch-stamped names.
fn restore_set_journal_path(dest: &std::path::Path) -> PathBuf {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "data".to_owned());
    match dest.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(format!("{name}.restore-journal.json"))
        }
        _ => PathBuf::from(format!("{name}.restore-journal.json")),
    }
}

fn restore_set(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let archive = positional(args, 0)?;
    let dest = positional(args, 1)?;
    let key = parse_key(args)?;
    let journal = restore_set_journal_path(&dest);
    if journal.is_file() {
        let recorded = std::fs::read_to_string(&journal).ok();
        let snapshot = recorded.as_deref().and_then(|raw| {
            serde_json::from_str::<serde_json::Value>(raw)
                .ok()
                .and_then(|value| {
                    value
                        .get("snapshot")
                        .and_then(serde_json::Value::as_str)
                        .map(PathBuf::from)
                })
        });
        if let Some(snapshot) = &snapshot
            && !dest.exists()
            && snapshot.exists()
        {
            // Crashed after renaming the live tree aside, before the
            // restore landed: put it back and let the operator retry.
            std::fs::rename(snapshot, &dest)?;
            let _ = std::fs::remove_file(&journal);
            return Err(format!(
                "recovered an interrupted restore-set: the previous data was restored from {}; re-run the restore",
                snapshot.display()
            )
            .into());
        }
        return Err(format!(
            "an interrupted restore-set journal exists at {}; the snapshot is kept at {}; verify the destination, then delete the journal and re-run",
            journal.display(),
            snapshot
                .as_ref()
                .map(|s| s.display().to_string())
                .unwrap_or_else(|| "(unknown)".to_owned())
        )
        .into());
    }
    let snapshot = if dest.exists() {
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let snapshot = dest.with_extension(format!("pre-restore-{epoch}"));
        // Journal FIRST (synced), then move the live tree: any crash
        // from here on is recoverable from the journal alone.
        write_synced_file(
            &journal,
            serde_json::json!({
                "dest": dest.display().to_string(),
                "snapshot": snapshot.display().to_string(),
            })
            .to_string()
            .as_bytes(),
        )?;
        std::fs::rename(&dest, &snapshot)?;
        println!("existing data snapshotted at {}", snapshot.display());
        Some(snapshot)
    } else {
        None
    };
    match hragents_ipc::backup_set::restore(&archive, &dest, key.as_deref()) {
        Ok(manifest) => {
            println!(
                "restore set: {} document(s), {} audit entries at {}",
                manifest.documents,
                manifest.audit_entries,
                dest.display()
            );
            if let Some(key) = key
                && let Ok(mut store) =
                    hragents_store::Store::open_encrypted(dest.join("hragents.db"), &key)
            {
                let _ = store.rebase_document_paths(&dest.join("documents"));
            }
            let _ = std::fs::remove_file(&journal);
            Ok(())
        }
        Err(error) => {
            if let Some(snapshot) = &snapshot
                && let Err(rollback_error) = std::fs::rename(snapshot, &dest)
            {
                return Err(format!(
                    "restore failed: {error}; rollback of the existing data also failed ({rollback_error}); the previous install is kept at {} (journal kept at {})",
                    snapshot.display(),
                    journal.display()
                )
                .into());
            }
            let _ = std::fs::remove_file(&journal);
            Err(error.into())
        }
    }
}

/// Recover on another machine (or Windows user): verify the database with the
/// exported recovery key, then write a locally protected `hragents.key`.
fn rewrap(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = positional(args, 0)?;
    let key = parse_key(args)?.ok_or("rewrap requires --key <recovery-key>")?;
    let db = data_dir.join("hragents.db");
    if !db.exists() {
        return Err(format!("database not found: {}", db.display()).into());
    }
    let store = open_store(&db, Some(&key))?;
    if store.integrity_check()? != "ok" {
        return Err("refusing rewrap: database integrity_check failed".into());
    }
    drop(store);
    hragents_store::keyfile::write_key(&data_dir, &key)?;
    println!(
        "key rewrapped for {} (database verified)",
        data_dir.display()
    );
    Ok(())
}

/// Restore a verified backup over a live path.
///
/// Contract (mirrors 16-restore-drill): verify the backup's integrity and
/// audit chain first and fail closed; refuse to overwrite a live DB that is
/// newer than the backup unless `--force`; snapshot the live DB aside before
/// swapping; copy via temp file + atomic rename; re-open and re-verify.
fn restore(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let backup_path = positional(args, 0)?;
    let target = positional(args, 1)?;
    let force = args.iter().any(|arg| arg == "--force");
    let key = parse_key(args)?;
    if !backup_path.exists() {
        return Err(format!("backup not found: {}", backup_path.display()).into());
    }

    // 1. Verify first, on the backup itself. Fail closed.
    let backup_store = open_store(&backup_path, key.as_deref())?;
    if backup_store.integrity_check()? != "ok" {
        return Err("refusing restore: backup integrity_check failed".into());
    }
    let verification = backup_store.verify_audit()?;
    let backup_entries = verification.entries;
    drop(backup_store);

    // 2. Refuse to overwrite a newer live DB without --force; snapshot the
    // live DB aside before touching it in every case.
    let mut live_snapshot: Option<PathBuf> = None;
    if target.exists() {
        // Flush any live WAL before snapshotting; a stale WAL must never be
        // replayed over the restored file.
        open_store(&target, key.as_deref())?.checkpoint()?;
        let live_mtime = std::fs::metadata(&target)?.modified()?;
        let backup_mtime = std::fs::metadata(&backup_path)?.modified()?;
        if live_mtime > backup_mtime && !force {
            return Err(format!(
                "refusing restore: live DB {} is newer than the backup; re-run with --force",
                target.display()
            )
            .into());
        }
        // Snapshot the live DB aside before touching it.
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let snapshot = target.with_extension(format!("pre-restore-{epoch}"));
        copy_synced(&target, &snapshot)?;
        println!("live DB snapshotted at {}", snapshot.display());
        live_snapshot = Some(snapshot);
    }

    // 3. Copy via temp file + atomic rename, then re-open and re-verify.
    if let Some(parent) = target.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let staging = target.with_extension("restore-staging");
    copy_synced(&backup_path, &staging)?;
    // Stale sidecars go BEFORE the swap: after it, a crash would leave
    // the old WAL beside the restored DB to be replayed over it.
    remove_db_sidecars(&target)?;
    std::fs::rename(&staging, &target)?;
    // 4. Re-verify the swapped-in file; on failure roll the live snapshot
    // back instead of stranding the unverifiable copy at the target path.
    let verification = (|| -> Result<usize, Box<dyn std::error::Error>> {
        let restored = open_store(&target, key.as_deref())?;
        if restored.integrity_check()? != "ok" {
            return Err("restored DB integrity_check failed".into());
        }
        let after = restored.verify_audit()?;
        if after.entries != backup_entries {
            return Err("audit entry count changed during copy".into());
        }
        Ok(after.entries)
    })();
    match verification {
        Ok(entries) => {
            println!(
                "restore: {} audit entries verified at {}",
                entries,
                target.display()
            );
            Ok(())
        }
        Err(error) => {
            if let Some(snapshot) = &live_snapshot {
                let rollback = (|| -> Result<(), Box<dyn std::error::Error>> {
                    let staging = target.with_extension("rollback-staging");
                    copy_synced(snapshot, &staging)?;
                    remove_db_sidecars(&target)?;
                    std::fs::rename(&staging, &target)?;
                    Ok(())
                })();
                return match rollback {
                    Ok(()) => Err(format!(
                        "restore failed after swap ({error}); the live DB was rolled back from {}",
                        snapshot.display()
                    )
                    .into()),
                    Err(rollback_error) => Err(format!(
                        "restore failed after swap ({error}); rollback also failed ({rollback_error}); the previous DB is kept at {}",
                        snapshot.display()
                    )
                    .into()),
                };
            }
            Err(format!("restore failed after swap: {error}").into())
        }
    }
}

/// Install a lone database snapshot (e.g. a `pre-migration-*.db` recovery
/// copy) into a data directory. This is the supported path for snapshots
/// that are not part of a `.hrbackup` set:
///
/// 1. the snapshot is verified with the recovery key through a no-migrate
///    open (integrity + audit chain head) before anything is installed;
/// 2. an existing live database is copied aside first (`--force` required
///    to replace it) and stale WAL/SHM sidecars are removed;
/// 3. the audit anchor is rewritten from the snapshot's chain tail under
///    the recovery key (paired vault handling is the app's Recovery flow:
///    launch the app and recover/enroll with the same key to rebuild the
///    key vault — this command deliberately fabricates neither).
fn restore_snapshot(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use hragents_store::keyfile;
    let snapshot = positional(args, 0)?;
    let data_dir = positional(args, 1)?;
    let force = args.iter().any(|arg| arg == "--force");
    let key = parse_key(args)?;
    if !snapshot.is_file() {
        return Err(format!("snapshot not found: {}", snapshot.display()).into());
    }
    if data_dir.join("hragents.rotate").exists() {
        return Err(
            "a key-rotation journal is pending in the target data dir; finish it by signing in once before installing a snapshot"
                .into(),
        );
    }
    let plaintext = keyfile::is_plaintext_sqlite(&snapshot)?;
    let anchor_key: &str = match (&key, plaintext) {
        (Some(key), _) => key.as_str(),
        (None, true) => "",
        (None, false) => return Err("an encrypted snapshot needs --key <recovery-key>".into()),
    };
    let (schema_version, seq, head) = {
        let store = open_probe_store(&snapshot, key.as_deref())?;
        if store.integrity_check()? != "ok" {
            return Err("refusing snapshot restore: integrity_check failed".into());
        }
        store.verify_audit()?;
        let (seq, head) = store.audit_tail()?;
        (store.schema_version()?, seq, head)
    };
    std::fs::create_dir_all(&data_dir)?;
    let target = data_dir.join("hragents.db");
    if target.exists() {
        if !force {
            return Err(format!("refusing to replace {} without --force", target.display()).into());
        }
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let aside = target.with_extension(format!("pre-restore-{epoch}"));
        copy_synced(&target, &aside)?;
        println!("existing database copied aside at {}", aside.display());
    }
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let staging = data_dir.join(format!("hragents.db.restore-tmp-{millis}"));
    copy_synced(&snapshot, &staging)?;
    // Sidecars before the swap (see restore()): never let the replaced
    // database's WAL sit beside the installed snapshot.
    remove_db_sidecars(&target)?;
    std::fs::rename(&staging, &target)?;
    let installed_version = {
        let store = open_probe_store(&target, key.as_deref())?;
        if store.integrity_check()? != "ok" {
            return Err("installed snapshot failed its integrity check".into());
        }
        store.schema_version()?
    };
    if installed_version != schema_version {
        return Err(format!(
            "installed snapshot schema {installed_version} disagrees with the verified snapshot ({schema_version})"
        )
        .into());
    }
    if let Some(head) = &head {
        hragents_store::audit_anchor::write(
            &data_dir,
            anchor_key,
            seq,
            head,
            UtcInstant::now().millis(),
        )
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;
    }
    println!(
        "snapshot installed at {} (schema v{schema_version}); launch the app and use Recovery with the same recovery key to rebuild the key vault",
        target.display()
    );
    Ok(())
}

trait StatusLabel {
    fn status_as_str(&self) -> &'static str;
}

impl StatusLabel for hragents_core::payroll::PayrollRun {
    fn status_as_str(&self) -> &'static str {
        match self.status {
            hragents_core::payroll::RunStatus::Draft => "draft",
            hragents_core::payroll::RunStatus::Computed => "computed",
            hragents_core::payroll::RunStatus::Approved => "approved",
            hragents_core::payroll::RunStatus::Cancelled => "cancelled",
            hragents_core::payroll::RunStatus::Superseded => "superseded",
        }
    }
}

#[allow(dead_code)]
fn _unused_now() -> UtcInstant {
    UtcInstant::now()
}
