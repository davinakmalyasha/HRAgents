mod auth;
mod config;
mod cv_storage;
mod error;
mod extract;
mod models;
mod routes;
mod store;

use auth::{AuthProvider, LocalAuth, SupabaseAuth};
use config::{AuthKind, Config, CvKind, StoreBackend};
use cv_storage::{CvStorage, FsStorage, PgFsStorage, PgStorage, SupabaseStorage};
use routes::{AppState, router};
use std::sync::Arc;

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    if let Err(message) = run().await {
        eprintln!("career-web gagal start: {message}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let config = Config::load();
    warn_session_secret(&config);

    let seed_candidates = store::default_seed_candidates(&config.jobs_seed_path);
    let (store_arc, cv_arc, store_label): (
        Arc<dyn crate::store::CareerStore>,
        Arc<dyn CvStorage>,
        &'static str,
    ) = match config.store_backend {
        StoreBackend::Json => {
            let store: Arc<dyn crate::store::CareerStore> = Arc::new(store::JsonStore::new(
                config.data_dir.clone(),
                config.jobs_seed_path.clone(),
            ));
            let cv: Arc<dyn CvStorage> = select_json_cv(&config);
            (store, cv, "json")
        }
        StoreBackend::Postgres => {
            let url = config
                .database_url
                .clone()
                .ok_or_else(|| "DATABASE_URL wajib diisi untuk backend postgres".to_owned())?;
            let pg = Arc::new(
                store::PostgresStore::connect(&url, &seed_candidates)
                    .await
                    .map_err(|e| e.to_string())?,
            );
            let pool = pg.pool().clone();
            let store: Arc<dyn crate::store::CareerStore> = pg;
            let cv: Arc<dyn CvStorage> = select_pg_cv(&config, pool);
            (store, cv, "postgres")
        }
    };

    let (auth_arc, auth_label): (Arc<dyn AuthProvider>, &'static str) = if config
        .supabase_auth_enabled()
    {
        let auth: Arc<dyn AuthProvider> = Arc::new(SupabaseAuth::new(
            store_arc.clone(),
            config.supabase_url.clone().unwrap_or_default(),
            config.supabase_anon_key.clone().unwrap_or_default(),
            config.session_ttl_secs,
        ));
        (auth, "supabase")
    } else {
        if matches!(config.auth_kind, AuthKind::Supabase) {
            eprintln!(
                "career-web: AUTH_PROVIDER=supabase tetapi SUPABASE_URL/ANON_KEY belum lengkap — memakai auth lokal"
            );
        }
        let auth: Arc<dyn AuthProvider> =
            Arc::new(LocalAuth::new(store_arc.clone(), config.session_ttl_secs));
        (auth, "local")
    };

    let cv_label = match config.cv_kind {
        CvKind::Pg => "pg",
        CvKind::Fs => "fs",
        CvKind::Supabase => "supabase",
    };
    let state = AppState {
        store: store_arc,
        auth: auth_arc,
        cv: cv_arc,
        config: Arc::new(config.clone()),
    };
    let addr = config.socket_addr();
    let mut line = format!(
        "career-web listening on http://{addr} (store: {store_label}, auth: {auth_label}, cv: {cv_label}, data: {})",
        config.data_dir.display()
    );
    if !config.public_base_url.is_empty() {
        line.push_str(&format!(", public_base_url: {}", config.public_base_url));
    }
    println!("{line}");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| e.to_string())?;
    axum::serve(listener, router(state))
        .await
        .map_err(|e| e.to_string())
}

fn warn_session_secret(config: &Config) {
    let secret = &config.session_secret;
    let weak =
        secret.trim().is_empty() || secret.contains("ganti-dengan") || secret.chars().count() < 32;
    if weak && matches!(config.auth_kind, AuthKind::Local) {
        eprintln!(
            "career-web: peringatan SESSION_SECRET kosong/placeholder/pendek — produksi wajib memakai rahasia acak >= 32 karakter (sesi disimpan sebagai sha256(token) acak 256-bit)"
        );
    }
}

fn supabase_storage(config: &Config, pool: Option<sqlx::PgPool>) -> Option<Arc<dyn CvStorage>> {
    let url = config.supabase_url.clone()?;
    let service = config.supabase_service_key.clone()?;
    if url.trim().is_empty() || service.trim().is_empty() {
        return None;
    }
    Some(Arc::new(SupabaseStorage::new(
        url,
        service,
        config.supabase_bucket.clone(),
        pool,
    )))
}

fn select_json_cv(config: &Config) -> Arc<dyn CvStorage> {
    match config.cv_kind {
        CvKind::Supabase => match supabase_storage(config, None) {
            Some(cv) => cv,
            None => {
                eprintln!(
                    "career-web: CV_STORAGE=supabase tetapi SUPABASE_URL/SERVICE_KEY belum lengkap — memakai fs"
                );
                Arc::new(FsStorage::new(&config.data_dir))
            }
        },
        CvKind::Pg => {
            eprintln!("career-web: CV_STORAGE=pg dengan store json tidak didukung — memakai fs");
            Arc::new(FsStorage::new(&config.data_dir))
        }
        CvKind::Fs => Arc::new(FsStorage::new(&config.data_dir)),
    }
}

fn select_pg_cv(config: &Config, pool: sqlx::PgPool) -> Arc<dyn CvStorage> {
    match config.cv_kind {
        CvKind::Pg => Arc::new(PgStorage::new(pool)),
        CvKind::Fs => Arc::new(PgFsStorage::new(pool, &config.data_dir)),
        CvKind::Supabase => match supabase_storage(config, Some(pool.clone())) {
            Some(cv) => cv,
            None => {
                eprintln!(
                    "career-web: CV_STORAGE=supabase tetapi SUPABASE_URL/SERVICE_KEY belum lengkap — memakai pg"
                );
                Arc::new(PgStorage::new(pool))
            }
        },
    }
}
