//! JSON answers in the form that all clients expect.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

pub(crate) fn json_no_store(value: Value) -> Response {
    let mut response = Json(value).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The reason of a failure, for the request log.
#[derive(Clone)]
pub(crate) struct ErrorDetail(pub(crate) String);

pub(crate) fn error_response(status: StatusCode, detail: impl Into<String>) -> Response {
    let detail = detail.into();
    let mut response = (status, Json(json!({ "detail": detail }))).into_response();
    response.extensions_mut().insert(ErrorDetail(detail));
    response
}
