mod auth;
mod config;
mod db;
mod download;
mod error;
mod items;
mod mcp;
mod oauth;
mod pages;
mod passkeys;
mod shares;
mod storage;
mod ui;

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Request, State},
    http::{Method, header::*},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
pub use config::Config;
pub use error::{Error, Result};
use std::{fs, sync::Arc};
use tokio::sync::Semaphore;
use tower_http::compression::predicate::{DefaultPredicate, Predicate};
use tower_http::{
    compression::CompressionLayer,
    cors::{Any, CorsLayer},
    limit::RequestBodyLimitLayer,
};

#[derive(Clone)]
pub struct App {
    cfg: Arc<Config>,
    db: db::Db,
    dummy: Arc<str>,
    crypto: Arc<Semaphore>,
    previews: Arc<Semaphore>,
    transfers: Arc<Semaphore>,
    archives: Arc<Semaphore>,
}

impl App {
    pub fn open(mut cfg: Config) -> Result<Self> {
        fs::create_dir_all(cfg.uploads.join(".thumbs"))?;
        let mut db = db::Db::open(&cfg.database)?;
        let dummy = auth::initialize(db.initial(), &mut cfg)?;
        Ok(Self {
            cfg: Arc::new(cfg),
            db,
            dummy: dummy.into(),
            crypto: Arc::new(Semaphore::new(3)),
            previews: Arc::new(Semaphore::new(2)),
            transfers: Arc::new(Semaphore::new(24)),
            archives: Arc::new(Semaphore::new(6)),
        })
    }
}

pub const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; frame-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

async fn headers(req: Request, next: Next) -> Response<Body> {
    let mut res = next.run(req).await;
    let stored = res.extensions().get::<download::StoredContent>().is_some();
    let h = res.headers_mut();
    h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.entry(REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("same-origin"));
    h.entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("private, no-store"));
    if !stored {
        h.entry(CONTENT_SECURITY_POLICY)
            .or_insert(HeaderValue::from_static(CSP));
        h.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        h.insert(
            "permissions-policy",
            HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
        );
    }
    res
}

async fn health(State(app): State<App>) -> Result<Json<serde_json::Value>> {
    app.db
        .run(|db| {
            db.query_row("SELECT 1", [], |_| Ok(()))?;
            Ok(())
        })
        .await?;
    Ok(Json(serde_json::json!({"status":"ok"})))
}

pub fn router(app: App) -> Router {
    let transfers = Router::new()
        .route("/admin/quick", post(storage::quick))
        .route("/{code}/upload", post(storage::upload))
        .layer(DefaultBodyLimit::disable())
        .layer(RequestBodyLimitLayer::new(
            (app.cfg.max_upload as usize).max(10 * 1024 * 1024 * 1024usize)
                + app.cfg.max_text
                + 2 * 1024 * 1024,
        ));

    let mut web = Router::new()
        .route("/", get(pages::home))
        .route("/login", get(pages::login).post(auth::login))
        .route("/logout", post(auth::logout))
        .route("/api/go", get(pages::go))
        .route("/api/session/{code}/info", get(shares::info))
        .route("/api/workspace", get(pages::workspace))
        .route(
            "/api/passkeys/{name}/{action}",
            post(passkeys::handle).layer(DefaultBodyLimit::max(65536)),
        )
        .route("/admin", get(pages::admin))
        .route("/admin/{panel}", get(pages::admin))
        .route("/admin/search", get(pages::search))
        .route("/admin/password", post(auth::change_password))
        .route("/admin/preferences", post(pages::preferences))
        .route("/admin/purge-expired", post(pages::purge))
        .route("/admin/session/create", post(shares::create))
        .route("/admin/session/{id}/get", get(shares::get))
        .route("/admin/session/{id}/{op}", post(shares::update))
        .route("/admin/upload/{id}/edit", post(items::edit))
        .route("/admin/upload/{id}/delete", post(items::delete))
        .route("/admin/uploads/delete", post(items::delete_many))
        .route("/admin/uploads/move", post(items::move_many))
        .route("/admin/tokens/create", post(oauth::personal))
        .route("/admin/tokens/{id}/revoke", post(oauth::remove))
        .route("/{code}", get(pages::share))
        .route("/{code}/qr", get(download::qr))
        .route("/{code}/verify-pin", post(shares::pin))
        .route("/{code}/download-batch", post(download::batch))
        .route(
            "/{code}/{op}/{id}",
            get(download::file).options(download::preflight),
        )
        .route(
            "/{code}/files/",
            get(download::relative).options(download::preflight),
        )
        .route(
            "/{code}/files/{*name}",
            get(download::relative).options(download::preflight),
        )
        .layer(DefaultBodyLimit::max(app.cfg.max_text + 128 * 1024))
        .merge(transfers);
    if app.cfg.mcp {
        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
            .allow_headers([
                AUTHORIZATION,
                CONTENT_TYPE,
                HeaderName::from_static("mcp-protocol-version"),
                HeaderName::from_static("mcp-session-id"),
                HeaderName::from_static("mcp-method"),
                HeaderName::from_static("mcp-name"),
            ])
            .expose_headers([WWW_AUTHENTICATE]);
        let api = Router::new()
            .route(
                "/.well-known/oauth-protected-resource",
                get(oauth::resource),
            )
            .route(
                "/.well-known/oauth-protected-resource/mcp",
                get(oauth::resource),
            )
            .route(
                "/.well-known/oauth-authorization-server",
                get(oauth::metadata),
            )
            .route(
                "/.well-known/oauth-authorization-server/mcp",
                get(oauth::metadata),
            )
            .route("/.well-known/openid-configuration", get(oauth::metadata))
            .route("/oauth/register", post(oauth::register))
            .route("/oauth/token", post(oauth::exchange))
            .route("/oauth/revoke", post(oauth::revoke))
            .layer(DefaultBodyLimit::max(65536))
            .merge(
                Router::new()
                    .route("/mcp", axum::routing::any(mcp::handle))
                    .route("/mcp/", axum::routing::any(mcp::handle))
                    .layer(DefaultBodyLimit::max(36 * 1024 * 1024)),
            )
            .layer(cors);
        web = web.merge(api).route(
            "/oauth/authorize",
            get(oauth::authorize).post(oauth::approve),
        );
    }
    // Range and Content-Length describe the bytes on disk, including plain text.
    let compress = DefaultPredicate::new().and(
        |_, _, _: &axum::http::HeaderMap, ext: &axum::http::Extensions| {
            ext.get::<download::StoredContent>().is_none()
        },
    );
    web.fallback(pages::missing)
        .layer(middleware::from_fn_with_state(app.clone(), auth::identify))
        .route("/healthz", get(health))
        .route("/static/{*asset}", get(ui::asset))
        .route("/favicon.ico", get(ui::favicon))
        .layer(middleware::from_fn(headers))
        .layer(CompressionLayer::new().compress_when(compress))
        .with_state(app)
}
