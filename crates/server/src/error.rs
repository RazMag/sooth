//! The one shape all errors have.

use std::time::Duration;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use host::ChangeError;
use host::files::WriteError;
use quadlet::QuadletFile;

use crate::types::{Conflict, ErrorBody, ErrorCode, FileText};

#[derive(Debug)]
pub(crate) struct ApiError {
    status: StatusCode,
    code: ErrorCode,
    message: String,
    /// For [`ErrorCode::TooManyAttempts`].
    retry_after: Option<u64>,
    /// For [`ErrorCode::Conflict`].
    conflict: Option<Box<Conflict>>,
}

impl ApiError {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let status = match code {
            ErrorCode::NotLoggedIn | ErrorCode::WrongPassword => StatusCode::UNAUTHORIZED,
            ErrorCode::TooManyAttempts => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::BadRequest => StatusCode::BAD_REQUEST,
            ErrorCode::NoCsrfHeader => StatusCode::FORBIDDEN,
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::Offline
            | ErrorCode::UnitFailed
            | ErrorCode::Conflict
            | ErrorCode::Exists
            | ErrorCode::InUse => StatusCode::CONFLICT,
            ErrorCode::Unreadable => StatusCode::UNPROCESSABLE_ENTITY,
            // Not 502: some proxies put their own page in place of that.
            ErrorCode::Machine | ErrorCode::Git | ErrorCode::NotReloaded | ErrorCode::Internal => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        Self {
            status,
            code,
            message: message.into(),
            retry_after: None,
            conflict: None,
        }
    }

    /// For people.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    pub(crate) fn conflict(message: String, current: Option<FileText>) -> Self {
        Self {
            conflict: Some(Box::new(Conflict { current })),
            ..Self::new(ErrorCode::Conflict, message)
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

impl From<ChangeError> for ApiError {
    fn from(error: ChangeError) -> Self {
        let message = error.to_string();
        match error {
            ChangeError::Write(WriteError::Other(why)) => why.into(),
            ChangeError::Write(WriteError::Conflict { current }) => {
                let current = current.map(|text| FileText::from(&QuadletFile::parse(&text)));
                Self::conflict(message, current)
            }
            ChangeError::NotStopped(_) => Self::new(ErrorCode::UnitFailed, message),
            ChangeError::Synced(_) => Self::new(ErrorCode::InUse, message),
            ChangeError::NotReloaded(_) => Self::new(ErrorCode::NotReloaded, message),
        }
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
        let (status, retry_after) = (self.status, self.retry_after);
        let mut response = (status, Json(ErrorBody::from(self))).into_response();
        if let Some(secs) = retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, secs.into());
        }
        response
    }
}

impl From<ApiError> for ErrorBody {
    fn from(error: ApiError) -> Self {
        let details = match (&error.conflict, error.retry_after) {
            (Some(conflict), _) => serde_json::to_value(conflict).ok(),
            (_, Some(secs)) => Some(serde_json::json!({ "retryAfter": secs })),
            _ => None,
        };
        Self {
            code: error.code,
            message: error.message,
            details,
        }
    }
}
