use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use dice_application::AppError;
use serde_json::json;

#[derive(Debug)]
pub struct ApiError(pub AppError);

impl From<AppError> for ApiError {
    fn from(value: AppError) -> Self {
        Self(value)
    }
}
impl From<sqlx::Error> for ApiError {
    fn from(value: sqlx::Error) -> Self {
        if let Some(code) = value
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref()
        {
            return match code {
                "23505" => Self(AppError::Conflict("resource already exists".into())),
                "23503" | "23514" | "23502" => Self(AppError::Validation(
                    "database constraint rejected the input".into(),
                )),
                _ => Self(AppError::Internal(value.to_string())),
            };
        }
        Self(AppError::Internal(value.to_string()))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self.0 {
            AppError::NotFound => (
                StatusCode::NOT_FOUND,
                "not_found",
                "Resource not found".into(),
            ),
            AppError::Unauthenticated => (
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "Authentication required".into(),
            ),
            AppError::Forbidden => (
                StatusCode::FORBIDDEN,
                "forbidden",
                "Permission denied".into(),
            ),
            AppError::Conflict(m) => (StatusCode::CONFLICT, "conflict", m),
            AppError::Validation(m) => (StatusCode::UNPROCESSABLE_ENTITY, "validation_error", m),
            AppError::Upstream(m) => (StatusCode::BAD_GATEWAY, "upstream_error", m),
            AppError::Internal(m) => {
                tracing::error!(error=%m,"request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "Internal server error".into(),
                )
            }
        };
        (
            status,
            Json(json!({"error":{"code":code,"message":message}})),
        )
            .into_response()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
