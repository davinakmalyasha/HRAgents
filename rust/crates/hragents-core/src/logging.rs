use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

struct LogFile {
    file: File,
    path: PathBuf,
    bytes: u64,
}

static LOG: OnceLock<Mutex<LogFile>> = OnceLock::new();
const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// Open the local log and install a panic hook that writes to it. The caller
/// protects the directory with the platform ACL after this returns.
pub fn init(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = data_dir.join("logs");
    std::fs::create_dir_all(&dir).map_err(|error| format!("create log dir: {error}"))?;
    let path = dir.join("hragents.log");
    let file = open_append(&path)?;
    let bytes = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let _ = LOG.set(Mutex::new(LogFile {
        file,
        path: path.clone(),
        bytes,
    }));
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|location| format!("{}:{}", location.file(), location.line()))
            .unwrap_or_else(|| "unknown".to_owned());
        error("panic", &format!("panic at {location}: {info}"));
        default_hook(info);
    }));
    Ok(path)
}

pub fn path() -> Option<PathBuf> {
    LOG.get()
        .and_then(|log| log.lock().ok())
        .map(|log| log.path.clone())
}

pub fn info(scope: &str, message: &str) {
    write("INFO", scope, message);
}

pub fn warn(scope: &str, message: &str) {
    write("WARN", scope, message);
}

pub fn error(scope: &str, message: &str) {
    write("ERROR", scope, message);
}

fn write(level: &str, scope: &str, message: &str) {
    let Some(log) = LOG.get() else {
        return;
    };
    let Ok(mut log) = log.lock() else {
        return;
    };
    let line = format!(
        "{} {level} [{scope}] {}\n",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0),
        message.replace(['\r', '\n'], " ")
    );
    if log.bytes + line.len() as u64 > MAX_BYTES {
        rotate(&mut log);
    }
    if log.file.write_all(line.as_bytes()).is_ok() {
        log.bytes += line.len() as u64;
        let _ = log.file.flush();
    }
}

fn rotate(log: &mut LogFile) {
    let directory = log.path.parent().unwrap_or(Path::new("."));
    let older = directory.join("hragents.log.2");
    let newer = directory.join("hragents.log.1");
    let _ = std::fs::remove_file(&older);
    let _ = std::fs::rename(&newer, &older);
    let _ = std::fs::rename(&log.path, &newer);
    if let Ok(file) = open_append(&log.path) {
        log.file = file;
        log.bytes = 0;
    }
}

fn open_append(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("open {}: {error}", path.display()))
}
