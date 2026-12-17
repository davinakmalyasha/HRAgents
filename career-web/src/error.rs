use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, message)
    }
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(401, message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, message)
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(409, message)
    }
    pub fn internal() -> Self {
        Self::new(500, "kesalahan internal server")
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for ApiError {}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (status, Json(json!({ "error": self.message }))).into_response()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("store io: {0}")]
    Io(String),
    #[error("store conflict: {0}")]
    Conflict(String),
    #[error("store not found")]
    NotFound,
    #[error("store backend: {0}")]
    Backend(String),
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Conflict(message) => ApiError::conflict(message),
            StoreError::NotFound => ApiError::not_found("tidak ditemukan"),
            other => {
                eprintln!("career-web store error: {other}");
                ApiError::internal()
            }
        }
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::RowNotFound => StoreError::NotFound,
            other => StoreError::Backend(other.to_string()),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("{0}")]
    Api(ApiError),
    #[error("store: {0}")]
    Store(#[from] StoreError),
}

impl AuthError {
    pub fn status_message(status: u16, message: impl Into<String>) -> Self {
        Self::Api(ApiError::new(status, message))
    }
}

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Api(api) => api,
            AuthError::Store(store) => store.into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CvError {
    #[error("cv storage: {0}")]
    Backend(String),
    #[error("store: {0}")]
    Store(#[from] StoreError),
}

impl From<CvError> for ApiError {
    fn from(error: CvError) -> Self {
        eprintln!("career-web cv storage error: {error}");
        ApiError::internal()
    }
}
