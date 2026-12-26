//! The one shape all errors have.

use std::time::Duration;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::types::{ErrorBody, ErrorCode};

#[derive(Debug)]
pub(crate) struct ApiError {
    status: StatusCode,
    code: ErrorCode,
    message: String,
    /// For [`ErrorCode::TooManyAttempts`].
    retry_after: Option<u64>,
}

impl ApiError {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let status = match code {
            ErrorCode::NotLoggedIn | ErrorCode::WrongPassword => StatusCode::UNAUTHORIZED,
            ErrorCode::TooManyAttempts => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::BadRequest => StatusCode::BAD_REQUEST,
            ErrorCode::NoCsrfHeader => StatusCode::FORBIDDEN,
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::Offline | ErrorCode::UnitFailed => StatusCode::CONFLICT,
            // Not 502: some proxies put their own page in place of that.
            ErrorCode::Machine | ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            code,
            message: message.into(),
            retry_after: None,
        }
    }

    pub(crate) fn too_many_attempts(wait: Duration) -> Self {
        // Rounded up, or trying again right then would be too early.
        let secs = wait.as_secs() + 1;
        Self {
            retry_after: Some(secs),
            ..Self::new(
                ErrorCode::TooManyAttempts,
                format!("too many wrong passwords. Try again in {secs} s"),
            )
        }
    }
}

impl From<host::Error> for ApiError {
    fn from(error: host::Error) -> Self {
        let code = match error {
            host::Error::Offline => ErrorCode::Offline,
            _ => ErrorCode::Machine,
        };
        Self::new(code, error.to_string())
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self {
            status: rejection.status(),
            ..Self::new(ErrorCode::BadRequest, rejection.body_text())
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let details = self
            .retry_after
            .map(|s| serde_json::json!({ "retryAfter": s }));
        let body = ErrorBody {
            code: self.code,
            message: self.message,
            details,
        };
        let mut response = (self.status, Json(body)).into_response();
        if let Some(secs) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, secs.into());
        }
        response
    }
}
