//! HTTP 路由分发：API、静态资源与 SPA 回退。

mod account;
mod data_import;
mod data_source;
mod manual_stops;
mod meta;
mod online;
mod reload;
mod search;
mod seat_rules;
mod settings;
mod snapshots;
mod static_files;
mod stops;
mod update;

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use percent_encoding::percent_decode_str;

use crate::http::{self, HttpError};
use crate::state::AppState;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new().fallback(dispatch).with_state(state)
}

#[derive(Debug, Default)]
pub(crate) struct QueryParams {
    values: HashMap<String, String>,
}

impl QueryParams {
    fn parse(raw: Option<&str>) -> Self {
        let mut values = HashMap::new();
        if let Some(raw) = raw {
            for (key, value) in form_urlencoded::parse(raw.as_bytes()) {
                if key.is_empty() {
                    continue;
                }
                values
                    .entry(key.into_owned())
                    .or_insert_with(|| value.into_owned());
            }
        }
        Self { values }
    }

    pub(crate) fn get(&self, name: &str) -> &str {
        self.values.get(name).map(String::as_str).unwrap_or("")
    }

    pub(crate) fn trimmed(&self, name: &str) -> String {
        self.get(name).trim().to_string()
    }
}

pub(crate) struct Ctx<'a> {
    pub state: &'a AppState,
    pub query: &'a QueryParams,
    pub headers: &'a HeaderMap,
    pub peer: Option<std::net::SocketAddr>,
}

struct PeerAddr(Option<std::net::SocketAddr>);

impl<S> FromRequestParts<S> for PeerAddr
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<ConnectInfo<std::net::SocketAddr>>()
                .map(|ConnectInfo(peer)| *peer),
        ))
    }
}

async fn dispatch(
    State(state): State<Arc<AppState>>,
    PeerAddr(peer): PeerAddr,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let method = parts.method;
    let path = match percent_decode_str(parts.uri.path()).decode_utf8() {
        Ok(path) => path.into_owned(),
        Err(_) => return http::text(StatusCode::BAD_REQUEST, "bad path\n"),
    };
    let query = QueryParams::parse(parts.uri.query());
    let ctx = Ctx {
        state: &state,
        query: &query,
        headers: &parts.headers,
        peer,
    };

    match path.as_str() {
        "/api/meta" => {
            if let Some(response) = reject_method(&method, &[Method::GET]) {
                return response;
            }
            meta::handle(&ctx).await
        }
        "/api/train/stops" => {
            if let Some(response) = reject_method(&method, &[Method::GET]) {
                return response;
            }
            stops::handle(&ctx).await
        }
        "/api/online/train" => {
            if let Some(response) = reject_method(&method, &[Method::GET]) {
                return response;
            }
            online::train(&ctx).await
        }
        "/api/online/seat-change" => {
            if let Some(response) = reject_method(&method, &[Method::GET]) {
                return response;
            }
            online::seat_change(&ctx).await
        }
        "/api/online/journey" => {
            if let Some(response) = reject_method(&method, &[Method::POST]) {
                return response;
            }
            online::journey(&ctx, body).await
        }
        "/api/online-consent" => match method {
            Method::GET => online::consent_status(&ctx).await,
            Method::PUT => online::set_consent(&ctx, body).await,
            _ => http::method_not_allowed(),
        },
        "/api/account/status" => account::status(&ctx, &method).await,
        "/api/account/trips" => account::trips(&ctx, &method).await,
        "/api/account/qr" => account::qr(&ctx, &method).await,
        "/api/account/qr/poll" => account::poll(&ctx, &method, body).await,
        "/api/account/logout" => account::logout(&ctx, &method).await,
        "/api/search" => {
            if let Some(response) = reject_method(&method, &[Method::POST]) {
                return response;
            }
            search::handle(&ctx, body).await
        }
        "/api/settings" => {
            if method == Method::GET {
                settings::load(&ctx).await
            } else if method == Method::PUT {
                settings::save(&ctx, body).await
            } else {
                http::method_not_allowed()
            }
        }
        "/api/manual-stops" => {
            if method == Method::GET {
                manual_stops::load(&ctx).await
            } else if method == Method::PUT {
                manual_stops::save(&ctx, body).await
            } else {
                http::method_not_allowed()
            }
        }
        "/api/seat-rules" => {
            if method == Method::GET {
                seat_rules::load(&ctx).await
            } else if method == Method::PUT {
                seat_rules::save(&ctx, body).await
            } else {
                http::method_not_allowed()
            }
        }
        "/api/reload" => {
            if let Some(response) = reject_method(&method, &[Method::POST]) {
                return response;
            }
            reload::handle(&ctx).await
        }
        "/api/data/import" => {
            if let Some(response) = reject_method(&method, &[Method::POST]) {
                return response;
            }
            data_import::handle(&ctx, body).await
        }
        "/api/data-source" => match method {
            Method::GET => data_source::load(&ctx).await,
            Method::PUT => data_source::save(&ctx, body).await,
            Method::DELETE => data_source::clear(&ctx).await,
            _ => http::method_not_allowed(),
        },
        "/api/snapshots/window" => {
            if let Some(response) = reject_method(&method, &[Method::GET]) {
                return response;
            }
            snapshots::window(&ctx).await
        }
        "/api/snapshots" => {
            if let Some(response) = reject_method(&method, &[Method::GET]) {
                return response;
            }
            snapshots::list(&ctx).await
        }
        "/api/snapshots/nearest" => {
            if let Some(response) = reject_method(&method, &[Method::GET]) {
                return response;
            }
            snapshots::nearest(&ctx).await
        }
        "/api/snapshots/sync" => {
            if let Some(response) = reject_method(&method, &[Method::POST]) {
                return response;
            }
            snapshots::sync(&ctx).await
        }
        "/api/update" => {
            if let Some(response) = reject_method(&method, &[Method::POST]) {
                return response;
            }
            update::handle(&ctx, body).await
        }
        _ => static_files::serve(&ctx, &method, &path).await,
    }
}

fn reject_method(method: &Method, expected: &[Method]) -> Option<Response> {
    if expected.iter().any(|item| item == method) {
        None
    } else {
        Some(http::method_not_allowed())
    }
}

pub(crate) fn error_response(error: anyhow::Error, label: &str) -> Response {
    let message = error.to_string();
    eprintln!("yizhuan {label}: {message}");
    http::json(
        StatusCode::INTERNAL_SERVER_ERROR,
        &serde_json::json!({ "error": message }),
    )
}

pub(crate) fn api_error(error: HttpError) -> Response {
    error.into_response()
}
