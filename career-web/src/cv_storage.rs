//! CvStorage seam: filesystem (dev), Postgres bytea / fs-row, Supabase
//! Storage. The stored bytes are the transcribed CV text (Node parity);
//! downloads serve them as `<external_id>-cv.txt`.

use crate::error::{CvError, StoreError};
use crate::store::BoxFut;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};
use std::path::PathBuf;

#[derive(Debug, Clone)]
// Meta is part of the seam contract (original filename/mime for a future
// raw-file download); the current download route serves the transcript.
#[allow(dead_code)]
pub struct CvDocument {
    pub bytes: Vec<u8>,
    pub filename: String,
    pub content_type: String,
}

pub trait CvStorage: Send + Sync {
    fn put<'a>(
        &'a self,
        external_id: &'a str,
        filename: &'a str,
        bytes: Vec<u8>,
    ) -> BoxFut<'a, Result<(), CvError>>;
    fn get<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<Option<CvDocument>, CvError>>;
    // Seam completeness (no delete endpoint in the Node contract); exercised
    // by storage unit tests and available to per-company adapters.
    #[allow(dead_code)]
    fn delete<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<(), CvError>>;
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn text_content_type(filename: &str) -> String {
    let lower = filename.to_lowercase();
    if lower.ends_with(".pdf") {
        "application/pdf".to_owned()
    } else if lower.ends_with(".docx") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document".to_owned()
    } else {
        "text/plain; charset=utf-8".to_owned()
    }
}

// ---------------------------------------------------------------------------
// FsStorage — DATA_DIR/cvs/<external_id>-cv.txt (Node layout)
// ---------------------------------------------------------------------------

pub struct FsStorage {
    cvs_dir: PathBuf,
}

impl FsStorage {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            cvs_dir: data_dir.join("cvs"),
        }
    }

    fn file_for(&self, external_id: &str) -> PathBuf {
        self.cvs_dir.join(format!("{external_id}-cv.txt"))
    }
}

impl CvStorage for FsStorage {
    fn put<'a>(
        &'a self,
        external_id: &'a str,
        _filename: &'a str,
        bytes: Vec<u8>,
    ) -> BoxFut<'a, Result<(), CvError>> {
        Box::pin(async move {
            std::fs::create_dir_all(&self.cvs_dir).map_err(|e| CvError::Backend(e.to_string()))?;
            std::fs::write(self.file_for(external_id), &bytes)
                .map_err(|e| CvError::Backend(e.to_string()))?;
            Ok(())
        })
    }

    fn get<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<Option<CvDocument>, CvError>> {
        Box::pin(async move {
            match std::fs::read(self.file_for(external_id)) {
                Ok(bytes) => Ok(Some(CvDocument {
                    bytes,
                    filename: format!("{external_id}-cv.txt"),
                    content_type: "text/plain; charset=utf-8".to_owned(),
                })),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(CvError::Backend(e.to_string())),
            }
        })
    }

    fn delete<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<(), CvError>> {
        Box::pin(async move {
            match std::fs::remove_file(self.file_for(external_id)) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(CvError::Backend(e.to_string())),
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Postgres-backed storage aligned to cv_documents rows. PgStorage keeps
// bytes in `content`; PgFsStorage writes fs files and records backend='fs'.
// ---------------------------------------------------------------------------

async fn resolve_application_id(pool: &PgPool, external_id: &str) -> Result<uuid::Uuid, CvError> {
    let row = sqlx::query("SELECT id FROM applications WHERE external_id = $1")
        .bind(external_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?;
    match row {
        Some(row) => row
            .try_get::<uuid::Uuid, _>("id")
            .map_err(|e| CvError::Store(StoreError::Backend(e.to_string()))),
        None => Err(CvError::Backend(format!(
            "application {external_id} not found for cv_documents"
        ))),
    }
}

async fn upsert_cv_row(
    pool: &PgPool,
    external_id: &str,
    filename: &str,
    bytes: &[u8],
    backend: &str,
    storage_path: Option<&str>,
    content: Option<&[u8]>,
) -> Result<(), CvError> {
    let application_id = resolve_application_id(pool, external_id).await?;
    let extracted = String::from_utf8_lossy(bytes).into_owned();
    sqlx::query(
        "INSERT INTO cv_documents (application_id, filename, mime, size_bytes, storage_backend, storage_path, content, extracted_text, sha256) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) \
         ON CONFLICT (application_id) DO UPDATE SET filename=EXCLUDED.filename, mime=EXCLUDED.mime, size_bytes=EXCLUDED.size_bytes, storage_backend=EXCLUDED.storage_backend, storage_path=EXCLUDED.storage_path, content=EXCLUDED.content, extracted_text=EXCLUDED.extracted_text, sha256=EXCLUDED.sha256",
    )
    .bind(application_id)
    .bind(filename)
    .bind(text_content_type(filename))
    .bind(bytes.len() as i64)
    .bind(backend)
    .bind(storage_path)
    .bind(content)
    .bind(extracted)
    .bind(sha256_hex(bytes))
    .execute(pool)
    .await
    .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?;
    Ok(())
}

pub struct PgStorage {
    pool: PgPool,
}

impl PgStorage {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl CvStorage for PgStorage {
    fn put<'a>(
        &'a self,
        external_id: &'a str,
        filename: &'a str,
        bytes: Vec<u8>,
    ) -> BoxFut<'a, Result<(), CvError>> {
        Box::pin(async move {
            upsert_cv_row(
                &self.pool,
                external_id,
                filename,
                &bytes,
                "pg",
                None,
                Some(&bytes),
            )
            .await
        })
    }

    fn get<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<Option<CvDocument>, CvError>> {
        Box::pin(async move {
            let application_id = resolve_application_id(&self.pool, external_id).await?;
            let row = sqlx::query(
                "SELECT filename, mime, content, extracted_text FROM cv_documents WHERE application_id = $1",
            )
            .bind(application_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?;
            let Some(row) = row else { return Ok(None) };
            let content: Option<Vec<u8>> = row
                .try_get("content")
                .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?;
            let bytes = match content {
                Some(bytes) => bytes,
                None => row
                    .try_get::<Option<String>, _>("extracted_text")
                    .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?
                    .unwrap_or_default()
                    .into_bytes(),
            };
            Ok(Some(CvDocument {
                bytes,
                filename: row
                    .try_get::<String, _>("filename")
                    .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?,
                content_type: row
                    .try_get::<String, _>("mime")
                    .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?,
            }))
        })
    }

    fn delete<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<(), CvError>> {
        Box::pin(async move {
            let application_id = resolve_application_id(&self.pool, external_id).await?;
            sqlx::query("DELETE FROM cv_documents WHERE application_id = $1")
                .bind(application_id)
                .execute(&self.pool)
                .await
                .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?;
            Ok(())
        })
    }
}

pub struct PgFsStorage {
    pool: PgPool,
    cvs_dir: PathBuf,
}

impl PgFsStorage {
    pub fn new(pool: PgPool, data_dir: &std::path::Path) -> Self {
        Self {
            pool,
            cvs_dir: data_dir.join("cvs"),
        }
    }
}

impl CvStorage for PgFsStorage {
    fn put<'a>(
        &'a self,
        external_id: &'a str,
        filename: &'a str,
        bytes: Vec<u8>,
    ) -> BoxFut<'a, Result<(), CvError>> {
        Box::pin(async move {
            std::fs::create_dir_all(&self.cvs_dir).map_err(|e| CvError::Backend(e.to_string()))?;
            let path_name = format!("{external_id}-cv.txt");
            std::fs::write(self.cvs_dir.join(&path_name), &bytes)
                .map_err(|e| CvError::Backend(e.to_string()))?;
            upsert_cv_row(
                &self.pool,
                external_id,
                filename,
                &bytes,
                "fs",
                Some(&path_name),
                None,
            )
            .await
        })
    }

    fn get<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<Option<CvDocument>, CvError>> {
        Box::pin(async move {
            let path_name = format!("{external_id}-cv.txt");
            match std::fs::read(self.cvs_dir.join(&path_name)) {
                Ok(bytes) => Ok(Some(CvDocument {
                    bytes,
                    filename: path_name,
                    content_type: "text/plain; charset=utf-8".to_owned(),
                })),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(CvError::Backend(e.to_string())),
            }
        })
    }

    fn delete<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<(), CvError>> {
        Box::pin(async move {
            let path_name = format!("{external_id}-cv.txt");
            let _ = std::fs::remove_file(self.cvs_dir.join(&path_name));
            let application_id = resolve_application_id(&self.pool, external_id).await?;
            sqlx::query("DELETE FROM cv_documents WHERE application_id = $1")
                .bind(application_id)
                .execute(&self.pool)
                .await
                .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?;
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------
// SupabaseStorage — Storage REST with the service key (server-only).
// Object key: cvs/<external_id>-cv.txt. Downloads use a signed URL.
// ---------------------------------------------------------------------------

pub struct SupabaseStorage {
    client: reqwest::Client,
    base_url: String,
    service_key: String,
    bucket: String,
    pool: Option<PgPool>,
}

impl SupabaseStorage {
    pub fn new(
        base_url: String,
        service_key: String,
        bucket: String,
        pool: Option<PgPool>,
    ) -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            service_key,
            bucket,
            pool,
        }
    }

    fn object_key(&self, external_id: &str) -> String {
        format!("cvs/{external_id}-cv.txt")
    }
}

impl CvStorage for SupabaseStorage {
    fn put<'a>(
        &'a self,
        external_id: &'a str,
        filename: &'a str,
        bytes: Vec<u8>,
    ) -> BoxFut<'a, Result<(), CvError>> {
        Box::pin(async move {
            let key = self.object_key(external_id);
            let url = format!(
                "{}/storage/v1/object/{}/{}",
                self.base_url, self.bucket, key
            );
            let response = self
                .client
                .post(&url)
                .header("apikey", &self.service_key)
                .header("Authorization", format!("Bearer {}", self.service_key))
                .header("Content-Type", "text/plain; charset=utf-8")
                .header("x-upsert", "true")
                .body(bytes.clone())
                .send()
                .await
                .map_err(|e| CvError::Backend(e.to_string()))?;
            if !response.status().is_success() {
                // Retry with PUT semantics via POST upsert can fail when the
                // object already exists on some API versions; surface it.
                return Err(CvError::Backend(format!(
                    "supabase storage put failed: {}",
                    response.status()
                )));
            }
            if let Some(pool) = &self.pool {
                upsert_cv_row(
                    pool,
                    external_id,
                    filename,
                    &bytes,
                    "supabase",
                    Some(&key),
                    None,
                )
                .await?;
            }
            Ok(())
        })
    }

    fn get<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<Option<CvDocument>, CvError>> {
        Box::pin(async move {
            let key = self.object_key(external_id);
            let sign_url = format!(
                "{}/storage/v1/object/sign/{}/{}",
                self.base_url, self.bucket, key
            );
            let response = self
                .client
                .post(&sign_url)
                .header("apikey", &self.service_key)
                .header("Authorization", format!("Bearer {}", self.service_key))
                .json(&serde_json::json!({ "expiresIn": 3600 }))
                .send()
                .await
                .map_err(|e| CvError::Backend(e.to_string()))?;
            if response.status() == reqwest::StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if !response.status().is_success() {
                return Err(CvError::Backend(format!(
                    "supabase storage sign failed: {}",
                    response.status()
                )));
            }
            let body: serde_json::Value = response
                .json()
                .await
                .map_err(|e| CvError::Backend(e.to_string()))?;
            let signed_path = body
                .get("signedURL")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let download_url = if signed_path.starts_with("http") {
                signed_path
            } else {
                format!("{}{signed_path}", self.base_url)
            };
            let bytes = self
                .client
                .get(&download_url)
                .send()
                .await
                .map_err(|e| CvError::Backend(e.to_string()))?
                .bytes()
                .await
                .map_err(|e| CvError::Backend(e.to_string()))?
                .to_vec();
            Ok(Some(CvDocument {
                bytes,
                filename: format!("{external_id}-cv.txt"),
                content_type: "text/plain; charset=utf-8".to_owned(),
            }))
        })
    }

    fn delete<'a>(&'a self, external_id: &'a str) -> BoxFut<'a, Result<(), CvError>> {
        Box::pin(async move {
            let key = self.object_key(external_id);
            let url = format!("{}/storage/v1/object/{}", self.base_url, self.bucket);
            let _ = self
                .client
                .delete(&url)
                .header("apikey", &self.service_key)
                .header("Authorization", format!("Bearer {}", self.service_key))
                .json(&serde_json::json!({ "prefixes": [key] }))
                .send()
                .await;
            if let Some(pool) = &self.pool {
                let application_id = resolve_application_id(pool, external_id).await?;
                sqlx::query("DELETE FROM cv_documents WHERE application_id = $1")
                    .bind(application_id)
                    .execute(pool)
                    .await
                    .map_err(|e| CvError::Store(StoreError::Backend(e.to_string())))?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[tokio::test]
    async fn fs_storage_put_get_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let storage: Arc<dyn CvStorage> = Arc::new(FsStorage::new(tmp.path()));
        storage
            .put("WEB-0001", "CV-01.txt", b"teks cv".to_vec())
            .await
            .unwrap();
        let got = storage.get("WEB-0001").await.unwrap().unwrap();
        assert_eq!(got.bytes, b"teks cv");
        assert!(got.filename.ends_with("-cv.txt"));
        storage.delete("WEB-0001").await.unwrap();
        assert!(storage.get("WEB-0001").await.unwrap().is_none());
        assert_eq!(sha256_hex(b"").len(), 64);
    }
}
