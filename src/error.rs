use axum::{
    Json,
    http::StatusCode as Status,
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Error {
    pub status: Status,
    pub message: String,
}

impl Error {
    pub fn new(status: Status, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    pub fn bad(s: impl Into<String>) -> Self {
        Self::new(Status::BAD_REQUEST, s)
    }
    pub fn forbidden() -> Self {
        Self::new(Status::FORBIDDEN, "You don't have access to this item.")
    }
    pub fn missing() -> Self {
        Self::new(Status::NOT_FOUND, "This item could not be found.")
    }
    pub fn closed() -> Self {
        Self::new(Status::GONE, "This link has closed.")
    }
    pub fn login() -> Self {
        Self::new(Status::UNAUTHORIZED, "Sign in to continue.")
    }
    pub fn limit() -> Self {
        Self::new(Status::PAYLOAD_TOO_LARGE, "This file is too large.")
    }
    pub fn busy() -> Self {
        Self::new(
            Status::TOO_MANY_REQUESTS,
            "Too many requests. Try again later.",
        )
    }
    pub fn internal(e: impl fmt::Display) -> Self {
        eprintln!("FileUpload: {e}");
        Self::new(
            Status::INTERNAL_SERVER_ERROR,
            "The server could not complete this request.",
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({"success":false,"error":self.message})),
        )
            .into_response()
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        match e {
            rusqlite::Error::QueryReturnedNoRows => Self::missing(),
            _ => Self::internal(e),
        }
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::NotFound {
            Self::missing()
        } else {
            Self::internal(e)
        }
    }
}
impl From<tokio::task::JoinError> for Error {
    fn from(e: tokio::task::JoinError) -> Self {
        Self::internal(e)
    }
}
impl From<axum::extract::multipart::MultipartError> for Error {
    fn from(e: axum::extract::multipart::MultipartError) -> Self {
        if e.status() == Status::PAYLOAD_TOO_LARGE {
            Self::limit()
        } else {
            Self::bad("Could not read the upload.")
        }
    }
}
