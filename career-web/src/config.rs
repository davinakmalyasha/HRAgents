//! Layered config: process env > .env file (loaded into process env by
//! dotenvy, never overriding real env vars) > TOML file > defaults.
//! Env names follow career-web/.env.example (C3); CAREER_WEB_* aliases and
//! legacy Node names (CAREER_WEB_PORT/DATA) are also accepted.

use serde::Deserialize;
use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreBackend {
    Json,
    Postgres,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthKind {
    Local,
    Supabase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CvKind {
    Pg,
    Fs,
    Supabase,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub bind: String,
    pub store_backend: StoreBackend,
    pub database_url: Option<String>,
    pub data_dir: PathBuf,
    pub jobs_seed_path: PathBuf,
    pub session_secret: String,
    pub session_ttl_secs: i64,
    pub public_base_url: String,
    pub supabase_url: Option<String>,
    pub supabase_anon_key: Option<String>,
    pub supabase_service_key: Option<String>,
    pub supabase_bucket: String,
    pub auth_kind: AuthKind,
    pub cv_kind: CvKind,
    pub cors_origins: Vec<String>,
    pub frontend_dist: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:18741".to_owned(),
            store_backend: StoreBackend::Json,
            database_url: None,
            data_dir: PathBuf::from("./data"),
            jobs_seed_path: PathBuf::from("seed/jobs.json"),
            session_secret: String::new(),
            session_ttl_secs: 7 * 24 * 60 * 60,
            public_base_url: String::new(),
            supabase_url: None,
            supabase_anon_key: None,
            supabase_service_key: None,
            supabase_bucket: "career-cvs".to_owned(),
            auth_kind: AuthKind::Local,
            cv_kind: CvKind::Fs,
            cors_origins: Vec::new(),
            frontend_dist: PathBuf::from("./frontend/dist"),
        }
    }
}

impl Config {
    pub fn socket_addr(&self) -> SocketAddr {
        self.bind
            .parse()
            .unwrap_or_else(|_| "127.0.0.1:18741".parse().expect("static addr"))
    }

    pub fn supabase_configured(&self) -> bool {
        self.supabase_url.is_some() && self.supabase_anon_key.is_some()
    }

    pub fn supabase_auth_enabled(&self) -> bool {
        matches!(self.auth_kind, AuthKind::Supabase) && self.supabase_configured()
    }

    pub fn load() -> Self {
        load_dotenv();
        let env = |key: &str| std::env::var(key).ok().filter(|v| !v.trim().is_empty());
        let file = read_file_config(&env);
        Self::resolve(file, &env)
    }

    pub fn resolve(file: Option<FileConfig>, env: &dyn Fn(&str) -> Option<String>) -> Self {
        let file = file.unwrap_or_default();
        let server = file.server.clone().unwrap_or_default();
        let store = file.store.clone().unwrap_or_default();
        let auth = file.auth.clone().unwrap_or_default();
        let storage = file.storage.clone().unwrap_or_default();

        let env_any = |names: &[&str]| -> Option<String> {
            names
                .iter()
                .find_map(|name| env(name).filter(|v| !v.trim().is_empty()))
        };
        let pick = |names: &[&str], file_value: Option<String>| -> Option<String> {
            env_any(names)
                .or(file_value)
                .filter(|v| !v.trim().is_empty())
        };

        let database_url = pick(
            &["DATABASE_URL", "CAREER_WEB_DATABASE_URL"],
            store
                .database_url
                .clone()
                .or_else(|| file.database_url.clone()),
        );

        let backend_raw = pick(
            &["CAREER_WEB_STORE", "CAREER_WEB_DATABASE"],
            store.backend.clone(),
        );
        let store_backend = match backend_raw
            .as_deref()
            .map(str::trim)
            .map(str::to_lowercase)
            .as_deref()
        {
            Some("postgres") | Some("pg") | Some("postgresql") => StoreBackend::Postgres,
            Some("json") | Some("file") | Some("fs") => StoreBackend::Json,
            _ => {
                if database_url.is_some() {
                    StoreBackend::Postgres
                } else {
                    StoreBackend::Json
                }
            }
        };

        // Bind: explicit bind wins; legacy CAREER_WEB_PORT only sets the port.
        let bind_env = env_any(&["BIND", "CAREER_WEB_BIND"]);
        let port_env = env_any(&["CAREER_WEB_PORT"]);
        let bind = if let Some(bind) = bind_env {
            bind
        } else if let Some(bind) = server.bind.clone().or_else(|| file.bind.clone()) {
            bind
        } else if let Some(port) = port_env.or_else(|| server.port.clone()) {
            format!("127.0.0.1:{port}")
        } else {
            "127.0.0.1:18741".to_owned()
        };

        let data_dir = PathBuf::from(
            pick(
                &["DATA_DIR", "CAREER_WEB_DATA"],
                server.data_dir.clone().or_else(|| file.data_dir.clone()),
            )
            .unwrap_or_else(|| "./data".to_owned()),
        );
        let frontend_dist = PathBuf::from(
            pick(
                &["FRONTEND_DIST", "CAREER_WEB_FRONTEND_DIST"],
                server
                    .frontend_dist
                    .clone()
                    .or_else(|| file.frontend_dist.clone()),
            )
            .unwrap_or_else(|| "./frontend/dist".to_owned()),
        );
        let jobs_seed_path = PathBuf::from(
            pick(
                &[
                    "CAREER_WEB_JOBS_SEED",
                    "JOBS_SEED_PATH",
                    "CAREER_WEB_JOBS_SEED_PATH",
                ],
                server.jobs_seed_path.clone(),
            )
            .unwrap_or_else(|| "seed/jobs.json".to_owned()),
        );
        let session_secret = pick(
            &["SESSION_SECRET", "CAREER_WEB_SESSION_SECRET"],
            server
                .session_secret
                .clone()
                .or_else(|| file.session_secret.clone()),
        )
        .unwrap_or_default();
        let session_ttl_secs = env_any(&[
            "SESSION_TTL_SECS",
            "CAREER_WEB_SESSION_TTL_SECS",
            "CAREER_WEB_SESSION_TTL_SECONDS",
            "SESSION_TTL_SECONDS",
        ])
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|v| *v > 0)
        .or_else(|| server.session_ttl_secs.or(server.session_ttl_seconds))
        .filter(|v| *v > 0)
        .unwrap_or(7 * 24 * 60 * 60);
        let public_base_url = pick(
            &["PUBLIC_BASE_URL", "CAREER_WEB_PUBLIC_BASE_URL"],
            server
                .public_base_url
                .clone()
                .or_else(|| file.public_base_url.clone()),
        )
        .unwrap_or_default();

        let supabase_url = pick(
            &["SUPABASE_URL"],
            auth.supabase_url
                .clone()
                .or_else(|| file.supabase_url.clone()),
        );
        let supabase_anon_key = pick(
            &["SUPABASE_ANON_KEY"],
            auth.supabase_anon_key
                .clone()
                .or_else(|| file.supabase_anon_key.clone()),
        );
        let supabase_service_key = pick(
            &["SUPABASE_SERVICE_KEY"],
            auth.supabase_service_key
                .clone()
                .or_else(|| file.supabase_service_key.clone()),
        );
        let supabase_bucket = pick(
            &["SUPABASE_STORAGE_BUCKET", "CAREER_WEB_SUPABASE_BUCKET"],
            storage.supabase_bucket.clone(),
        )
        .unwrap_or_else(|| "career-cvs".to_owned());

        let auth_raw = pick(&["AUTH_PROVIDER", "CAREER_WEB_AUTH"], auth.provider.clone());
        let auth_kind = match auth_raw
            .as_deref()
            .map(str::trim)
            .map(str::to_lowercase)
            .as_deref()
        {
            Some("supabase") => AuthKind::Supabase,
            Some("local") => AuthKind::Local,
            _ => {
                if supabase_url.is_some() && supabase_anon_key.is_some() {
                    AuthKind::Supabase
                } else {
                    AuthKind::Local
                }
            }
        };

        let cv_raw = pick(
            &["CV_STORAGE", "CAREER_WEB_CV_STORAGE"],
            storage.cv_backend.clone(),
        );
        let cv_kind = match cv_raw
            .as_deref()
            .map(str::trim)
            .map(str::to_lowercase)
            .as_deref()
        {
            Some("pg") | Some("postgres") | Some("postgresql") => CvKind::Pg,
            Some("fs") | Some("file") | Some("local") => CvKind::Fs,
            Some("supabase") => CvKind::Supabase,
            _ => match store_backend {
                StoreBackend::Postgres => CvKind::Pg,
                StoreBackend::Json => CvKind::Fs,
            },
        };

        let cors_origins = {
            let from_env = env_any(&["CORS_ORIGINS", "CAREER_WEB_CORS_ORIGINS", "CORS_ORIGIN"]);
            match from_env {
                Some(v) => split_csv(&v),
                None => match file
                    .cors_origins
                    .clone()
                    .or_else(|| server.cors_origins.clone())
                {
                    Some(FileOrigins::List(items)) => items,
                    Some(FileOrigins::Csv(s)) => split_csv(&s),
                    None => Vec::new(),
                },
            }
        };

        Self {
            bind,
            store_backend,
            database_url,
            data_dir,
            jobs_seed_path,
            session_secret,
            session_ttl_secs,
            public_base_url,
            supabase_url,
            supabase_anon_key,
            supabase_service_key,
            supabase_bucket,
            auth_kind,
            cv_kind,
            cors_origins,
            frontend_dist,
        }
    }
}

fn split_csv(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn load_dotenv() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let candidates = [
        cwd.join(".env"),
        cwd.join("career-web").join(".env"),
        cwd.join("..").join(".env"),
    ];
    for candidate in &candidates {
        if candidate.is_file() {
            let _ = dotenvy::from_path(candidate);
            return;
        }
    }
}

fn read_file_config(env: &dyn Fn(&str) -> Option<String>) -> Option<FileConfig> {
    let explicit = env("CAREER_WEB_CONFIG");
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let candidates: Vec<PathBuf> = match explicit {
        Some(path) => vec![PathBuf::from(path)],
        None => vec![
            cwd.join("career-web.toml"),
            cwd.join("config.toml"),
            cwd.join("career-web").join("career-web.toml"),
            cwd.join("career-web").join("config.toml"),
        ],
    };
    for candidate in &candidates {
        if candidate.is_file() {
            return match std::fs::read_to_string(candidate) {
                Ok(text) => match toml::from_str::<FileConfig>(&text) {
                    Ok(parsed) => Some(parsed),
                    Err(error) => {
                        eprintln!(
                            "career-web config {} tidak terbaca: {error}",
                            candidate.display()
                        );
                        None
                    }
                },
                Err(_) => None,
            };
        }
    }
    None
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileConfig {
    pub server: Option<FileServer>,
    pub store: Option<FileStore>,
    pub auth: Option<FileAuth>,
    pub storage: Option<FileStorage>,
    pub bind: Option<String>,
    pub database_url: Option<String>,
    pub data_dir: Option<String>,
    pub frontend_dist: Option<String>,
    pub session_secret: Option<String>,
    pub public_base_url: Option<String>,
    pub supabase_url: Option<String>,
    pub supabase_anon_key: Option<String>,
    pub supabase_service_key: Option<String>,
    pub cors_origins: Option<FileOrigins>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileServer {
    pub bind: Option<String>,
    pub port: Option<String>,
    pub data_dir: Option<String>,
    pub frontend_dist: Option<String>,
    pub session_secret: Option<String>,
    pub session_ttl_secs: Option<i64>,
    pub session_ttl_seconds: Option<i64>,
    pub public_base_url: Option<String>,
    pub jobs_seed_path: Option<String>,
    pub cors_origins: Option<FileOrigins>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileStore {
    pub backend: Option<String>,
    pub database_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileAuth {
    pub provider: Option<String>,
    pub supabase_url: Option<String>,
    pub supabase_anon_key: Option<String>,
    pub supabase_service_key: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileStorage {
    pub cv_backend: Option<String>,
    pub supabase_bucket: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FileOrigins {
    List(Vec<String>),
    Csv(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_from(map: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let owned: HashMap<String, String> = map
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key: &str| owned.get(key).cloned()
    }

    fn file_from(toml_text: &str) -> Option<FileConfig> {
        toml::from_str(toml_text).unwrap()
    }

    #[test]
    fn defaults_json_without_database_url() {
        let cfg = Config::resolve(None, &env_from(&[]));
        assert_eq!(cfg.store_backend, StoreBackend::Json);
        assert_eq!(cfg.bind, "127.0.0.1:18741");
        assert_eq!(cfg.auth_kind, AuthKind::Local);
        assert_eq!(cfg.cv_kind, CvKind::Fs);
        assert_eq!(cfg.session_ttl_secs, 604800);
    }

    #[test]
    fn env_beats_file_and_file_beats_defaults() {
        let file = file_from(
            "[server]\nbind = \"127.0.0.1:9999\"\ndata_dir = \"./file-data\"\n\
             [auth]\nprovider = \"supabase\"\n\
             [storage]\ncv_backend = \"supabase\"\n",
        );
        let cfg = Config::resolve(file.clone(), &env_from(&[("BIND", "127.0.0.1:1111")]));
        assert_eq!(cfg.bind, "127.0.0.1:1111"); // env wins
        assert_eq!(cfg.data_dir, PathBuf::from("./file-data")); // file wins over default

        let cfg2 = Config::resolve(file, &env_from(&[]));
        assert_eq!(cfg2.bind, "127.0.0.1:9999");
        assert_eq!(cfg2.auth_kind, AuthKind::Supabase);
        assert_eq!(cfg2.cv_kind, CvKind::Supabase);
    }

    #[test]
    fn database_url_alone_selects_postgres_but_explicit_store_wins() {
        let cfg = Config::resolve(
            None,
            &env_from(&[("DATABASE_URL", "postgresql://u@127.0.0.1:5432/db")]),
        );
        assert_eq!(cfg.store_backend, StoreBackend::Postgres);
        assert_eq!(cfg.cv_kind, CvKind::Pg);

        let cfg_json = Config::resolve(
            None,
            &env_from(&[
                ("DATABASE_URL", "postgresql://u@127.0.0.1:5432/db"),
                ("CAREER_WEB_DATABASE", "json"),
            ]),
        );
        assert_eq!(cfg_json.store_backend, StoreBackend::Json);
    }

    #[test]
    fn legacy_port_and_data_envs() {
        let cfg = Config::resolve(
            None,
            &env_from(&[
                ("CAREER_WEB_PORT", "18888"),
                ("CAREER_WEB_DATA", "/tmp/cw-data"),
            ]),
        );
        assert_eq!(cfg.bind, "127.0.0.1:18888");
        assert_eq!(cfg.data_dir, PathBuf::from("/tmp/cw-data"));
    }

    #[test]
    fn cors_csv_and_file_list() {
        let cfg = Config::resolve(
            None,
            &env_from(&[("CORS_ORIGINS", "https://a.example, https://b.example")]),
        );
        assert_eq!(
            cfg.cors_origins,
            vec!["https://a.example", "https://b.example"]
        );

        let file = file_from("cors_origins = [\"https://x.example\"]\n");
        let cfg2 = Config::resolve(file, &env_from(&[]));
        assert_eq!(cfg2.cors_origins, vec!["https://x.example"]);
    }
}
