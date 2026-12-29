// OAuth authorization-code flow for the single local MCP resource. The browser
// consents to a stored request. Codes, refresh tokens and bearer tokens are
// single-purpose opaque values. Only their digests are kept in SQLite.
use crate::{
    App, Error, Result,
    auth::{self, Client, Owner, digest, redirect, token},
    db::{Time, log, now},
};
use axum::{
    Extension, Form, Json,
    extract::{OriginalUri, Path, Query, State},
    http::{HeaderMap, StatusCode as Status, header},
    response::{IntoResponse, Response},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use subtle::ConstantTimeEq;
use time::SignedDuration as Duration;
use url::Url;

const READ: &str = "files.read";
const WRITE: &str = "files.write";
fn scope(write: bool) -> &'static str {
    if write {
        "files.read files.write"
    } else {
        READ
    }
}

fn fail(err: &str) -> Response {
    let code = if err == "invalid_client" {
        Status::UNAUTHORIZED
    } else {
        Status::BAD_REQUEST
    };
    (code, Json(json!({"error":err}))).into_response()
}

pub async fn resource(Extension(c): Extension<Client>) -> Json<Value> {
    Json(
        json!({"resource":format!("{}/mcp",c.base),"resource_name":"FileUpload","authorization_servers":[c.base],
        "scopes_supported":[READ,WRITE],"bearer_methods_supported":["header"]}),
    )
}
pub async fn metadata(Extension(c): Extension<Client>) -> Json<Value> {
    let b = c.base;
    Json(
        json!({"issuer":b,"authorization_endpoint":format!("{b}/oauth/authorize"),
        "registration_endpoint":format!("{b}/oauth/register"),"token_endpoint":format!("{b}/oauth/token"),
        "revocation_endpoint":format!("{b}/oauth/revoke"),"scopes_supported":[READ,WRITE],
        "response_types_supported":["code"],"response_modes_supported":["query"],
        "grant_types_supported":["authorization_code","refresh_token"],"code_challenge_methods_supported":["S256"],
        "token_endpoint_auth_methods_supported":["none","client_secret_basic","client_secret_post"],
        "authorization_response_iss_parameter_supported":true}),
    )
}

fn loopback(url: &Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

fn callback(raw: &str) -> Option<Url> {
    if raw.len() > 1000
        || !raw.is_ascii()
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let u = Url::parse(raw).ok()?;
    if u.fragment().is_some() || !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    if u.scheme() == "https"
        || loopback(&u)
        || matches!(u.scheme(), "cursor" | "vscode" | "vscode-insiders")
        || (u.scheme().contains('.') && !u.cannot_be_a_base())
    {
        Some(u)
    } else {
        None
    }
}

fn same_callback(wanted: &str, known: &str) -> bool {
    if wanted == known {
        return true;
    }
    let (Some(mut a), Some(mut b)) = (callback(wanted), callback(known)) else {
        return false;
    };
    if !loopback(&a) || !loopback(&b) {
        return false;
    }
    let _ = a.set_port(None);
    let _ = b.set_port(None);
    a == b
}
fn valid_target(base: &str, raw: &str) -> bool {
    raw.is_empty()
        || raw.trim_end_matches('/') == base
        || raw.trim_end_matches('/') == format!("{base}/mcp")
}

#[derive(Deserialize)]
pub struct Registration {
    #[serde(default)]
    client_name: String,
    #[serde(default)]
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
}
pub async fn register(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Json(body): Json<Registration>,
) -> Result<Response> {
    app.db
        .throttle(format!("register:{}", c.ip), 30, 3600)
        .await?;
    if !(1..=10).contains(&body.redirect_uris.len())
        || body.redirect_uris.iter().any(|s| callback(s).is_none())
    {
        return Ok(fail("invalid_redirect_uri"));
    }
    let method = body.token_endpoint_auth_method.as_deref().unwrap_or("none");
    if !matches!(
        method,
        "none" | "client_secret_basic" | "client_secret_post"
    ) {
        return Ok(fail("invalid_client_metadata"));
    }
    let name: String = body
        .client_name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    let name = if name.is_empty() {
        "Unnamed app".to_owned()
    } else {
        name
    };
    let client = token();
    let secret = (method != "none").then(token);
    let mut res = json!({"client_id":client,"client_id_issued_at":now().assume_utc().unix_timestamp(),"client_name":name,
        "redirect_uris":body.redirect_uris,"grant_types":["authorization_code","refresh_token"],
        "response_types":["code"],"token_endpoint_auth_method":method});
    if let Some(raw) = &secret {
        res["client_secret"] = json!(raw);
        res["client_secret_expires_at"] = json!(0)
    }
    app.db
        .write(move |db| {
            if db.query_row("SELECT count(*) FROM o_auth_client", [], |r| r.get::<_, i64>(0))? >= 500 {
                db.execute(
                    "DELETE FROM o_auth_client WHERE created_at<datetime('now','-1 hour') AND
                client_id NOT IN (SELECT client_id FROM api_token WHERE client_id IS NOT NULL)
                AND client_id NOT IN (SELECT client_id FROM o_auth_code)",
                    [],
                )?;
                if db.query_row("SELECT count(*) FROM o_auth_client", [], |r| r.get::<_, i64>(0))? >= 500 {
                    return Err(Error::busy());
                }
            }
            db.execute(
                "INSERT INTO o_auth_client(client_id,client_secret_hash,client_name,redirect_uris,created_at)
            VALUES(?,?,?,?,?)",
                params![client, secret.map(digest), name, json!(body.redirect_uris).to_string(), now()],
            )?;
            Ok((Status::CREATED, Json(res)).into_response())
        })
        .await
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    response_type: String,
    client_id: String,
    redirect_uri: String,
    state: String,
    scope: String,
    code_challenge: String,
    code_challenge_method: String,
    resource: String,
}
impl Request {
    fn back(&self, issuer: &str, key: &str, value: &str) -> Result<Response> {
        let mut to = callback(&self.redirect_uri).ok_or_else(Error::forbidden)?;
        to.query_pairs_mut()
            .append_pair(key, value)
            .append_pair("iss", issuer);
        if !self.state.is_empty() {
            to.query_pairs_mut().append_pair("state", &self.state);
        }
        Ok(redirect(to.as_str()))
    }
    fn can_write(&self) -> bool {
        self.scope.split_whitespace().any(|s| s == WRITE)
    }
    fn validate(&self, base: &str) -> Option<&'static str> {
        if self.response_type != "code" {
            return Some("unsupported_response_type");
        }
        if self.code_challenge_method != "S256"
            || self.code_challenge.len() != 43
            || !self
                .code_challenge
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Some("invalid_request");
        }
        if !valid_target(base, &self.resource) {
            return Some("invalid_target");
        }
        if self
            .scope
            .split_whitespace()
            .any(|s| !matches!(s, READ | WRITE | "offline_access"))
        {
            return Some("invalid_scope");
        }
        None
    }
}

pub async fn authorize(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    OriginalUri(uri): OriginalUri,
    Query(mut q): Query<Request>,
) -> Result<Response> {
    let id = q.client_id.clone();
    let client = app
        .db
        .run(move |db| {
            Ok(db
                .query_row(
                    "SELECT coalesce(client_name,'Unnamed app'),redirect_uris FROM o_auth_client
        WHERE client_id=?",
                    [id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?)
        })
        .await?;
    let Some((name, uris)) = client else {
        return Ok(fail("invalid_client_metadata"));
    };
    let known: Vec<String> = serde_json::from_str(&uris).map_err(Error::internal)?;
    if q.redirect_uri.is_empty() && known.len() == 1 {
        q.redirect_uri = known[0].clone()
    }
    let Some(url) = callback(&q.redirect_uri)
        .filter(|_| known.iter().any(|s| same_callback(&q.redirect_uri, s)))
    else {
        return Ok(fail("invalid_redirect_uri"));
    };
    if let Some(err) = q.validate(&c.base) {
        return q.back(&c.base, "error", err);
    }
    if c.user.is_none() {
        return Ok(redirect(&format!(
            "/login?next={}",
            utf8_percent_encode(&uri.to_string(), NON_ALPHANUMERIC)
        )));
    }
    let raw = token();
    let ticket = digest(&raw);
    let session = c.session.clone();
    let request = json!(q).to_string();
    app.db
        .run(move |db| {
            db.execute(
                "INSERT INTO consent(ticket,session,request,expires_at) VALUES(?,?,?,?)",
                params![ticket, session, request, now() + Duration::minutes(10)],
            )?;
            Ok(())
        })
        .await?;
    let origin = if matches!(url.scheme(), "http" | "https") {
        url.origin().ascii_serialization()
    } else {
        format!("{}:", url.scheme())
    };
    let mut res = crate::ui::render(
        "oauth_consent.html",
        json!({
            "client_name": name,
            "current_user": {"username": c.username()},
            "return_host": origin,
            "ticket": raw,
            "scope": scope(q.can_write()),
        }),
    )?;
    let csp = crate::CSP.replace(
        "form-action 'self'",
        &format!("form-action 'self' {origin}"),
    );
    res.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        csp.parse().map_err(Error::internal)?,
    );
    Ok(res)
}

#[derive(Deserialize)]
pub struct Decision {
    ticket: String,
    decision: String,
    #[serde(default)]
    scope: String,
}
pub async fn approve(
    State(app): State<App>,
    Owner(c): Owner,
    Form(d): Form<Decision>,
) -> Result<Response> {
    app.db
        .write(move |db| {
            let user = c.active_owner(db)?;
            let raw: String = db
                .query_row(
                    "DELETE FROM consent WHERE ticket=? AND session=? AND expires_at>? RETURNING request",
                    params![digest(d.ticket), c.session, now()],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| Error::bad("This connection request expired."))?;
            let q: Request = serde_json::from_str(&raw).map_err(Error::internal)?;
            if d.decision != "allow" {
                return q.back(&c.base, "error", "access_denied");
            }
            let code = token();
            // The form may narrow permissions. Only the server-side ticket can authorize writes.
            let rights = scope(q.can_write() && d.scope.split_whitespace().any(|s| s == WRITE));
            db.execute(
                "INSERT INTO o_auth_code(code_hash,client_id,user_id,redirect_uri,scope,code_challenge,resource,expires_at)
            VALUES(?,?,?,?,?,?,?,?)",
                params![
                    digest(&code),
                    q.client_id,
                    user,
                    q.redirect_uri,
                    rights,
                    q.code_challenge,
                    format!("{}/mcp", c.base),
                    now() + Duration::minutes(5)
                ],
            )?;
            let name: String = db.query_row("SELECT coalesce(client_name,'App') FROM o_auth_client WHERE client_id=?", [&q.client_id], |r| r.get(0))?;
            log(db, user, "app_connected", &name, None, c.actor())?;
            q.back(&c.base, "code", &code)
        })
        .await
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Exchange {
    client_id: String,
    client_secret: String,
    grant_type: String,
    scope: String,
    code: String,
    code_verifier: String,
    redirect_uri: String,
    resource: String,
    refresh_token: String,
}
impl Exchange {
    fn verifier_ok(&self, challenge: &str) -> bool {
        let verifier = self.code_verifier.as_bytes();
        (43..=128).contains(&verifier.len())
            && verifier
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(b))
            && bool::from(
                URL_SAFE_NO_PAD
                    .encode(Sha256::digest(verifier))
                    .as_bytes()
                    .ct_eq(challenge.as_bytes()),
            )
    }
}

pub async fn exchange(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    headers: HeaderMap,
    Form(mut b): Form<Exchange>,
) -> Result<Response> {
    if let Some(raw) = auth::get(&headers, "authorization").and_then(|v| v.strip_prefix("Basic ")) {
        let decoded = STANDARD
            .decode(raw)
            .ok()
            .and_then(|v| String::from_utf8(v).ok())
            .unwrap_or_default();
        let Some((id, s)) = decoded.split_once(':') else {
            return Ok(fail("invalid_client"));
        };
        b.client_id = id.to_owned();
        b.client_secret = s.to_owned();
    }
    if !valid_target(&c.base, &b.resource) {
        return Ok(fail("invalid_target"));
    }
    app.db
        .write(move |db| {
            let client = db
                .query_row("SELECT client_secret_hash,client_name FROM o_auth_client WHERE client_id=?", [&b.client_id], |r| {
                    Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))
                })
                .optional()?;
            let Some((secret, name)) = client else { return Ok(fail("invalid_client")) };
            if secret.is_some_and(|s| !bool::from(digest(&b.client_secret).as_bytes().ct_eq(s.as_bytes()))) {
                return Ok(fail("invalid_client"));
            }
            let (user, rights, renew) = match b.grant_type.as_str() {
                "authorization_code" => {
                    let grant = db
                        .query_row(
                            "DELETE FROM o_auth_code WHERE code_hash=? AND client_id=? AND expires_at>?
                    RETURNING user_id,scope,redirect_uri,code_challenge,resource",
                            params![digest(&b.code), b.client_id, now()],
                            |r| {
                                Ok((
                                    r.get::<_, i64>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                    r.get::<_, String>(3)?,
                                    r.get::<_, Option<String>>(4)?,
                                ))
                            },
                        )
                        .optional()?;
                    let Some((user, rights, redirect, challenge, target)) = grant else {
                        return Ok(fail("invalid_grant"));
                    };
                    if redirect != b.redirect_uri || !b.verifier_ok(&challenge) || target.is_some_and(|s| !valid_target(&c.base, &s)) {
                        return Ok(fail("invalid_grant"));
                    }
                    (user, rights, None)
                }
                "refresh_token" => {
                    let grant = db
                        .query_row(
                            "SELECT id,user_id,scope,resource FROM api_token WHERE refresh_hash=? AND client_id=?
                    AND kind='oauth' AND refresh_expires_at>?",
                            params![digest(&b.refresh_token), b.client_id, now()],
                            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?)),
                        )
                        .optional()?;
                    let Some((id, user, mut rights, target)) = grant else { return Ok(fail("invalid_grant")) };
                    if target.is_some_and(|s| !valid_target(&c.base, &s)) {
                        return Ok(fail("invalid_target"));
                    }
                    if !b.scope.trim().is_empty() {
                        if b.scope.split_whitespace().any(|s| !rights.split_whitespace().any(|r| s == r)) {
                            return Ok(fail("invalid_scope"));
                        }
                        rights = b.scope.clone();
                    }
                    (user, rights, Some(id))
                }
                _ => return Ok(fail("unsupported_grant_type")),
            };
            let access = token();
            let refresh = token();
            let t = now();
            let access_until = t + Duration::hours(1);
            let refresh_until = t + Duration::days(60);
            if let Some(id) = renew {
                // Keep the connection ID stable so an already open settings page
                // can still revoke this grant after a background refresh.
                let changed = db.execute(
                    "UPDATE api_token SET token_hash=?, refresh_hash=?, scope=?,
                     expires_at=?, refresh_expires_at=? WHERE id=? AND refresh_hash=?",
                    params![digest(&access), digest(&refresh), rights, access_until,
                        refresh_until, id, digest(&b.refresh_token)],
                )?;
                if changed != 1 {
                    return Ok(fail("invalid_grant"));
                }
            } else {
                db.execute(
                    "INSERT INTO api_token(user_id,kind,name,client_id,token_hash,refresh_hash,scope,resource,
                     created_at,expires_at,refresh_expires_at) VALUES(?,'oauth',?,?,?,?,?,?,?,?,?)",
                    params![user, name, b.client_id, digest(&access), digest(&refresh), rights,
                        format!("{}/mcp", c.base), t, access_until, refresh_until],
                )?;
            }
            Ok(Json(json!({"access_token":access,"token_type":"Bearer","expires_in":3600,"refresh_token":refresh,"scope":rights})).into_response())
        })
        .await
}

pub async fn revoke(
    State(app): State<App>,
    Form(b): Form<HashMap<String, String>>,
) -> Result<Json<Value>> {
    if let Some(raw) = b.get("token") {
        let key = digest(raw);
        app.db
            .run(move |db| {
                db.execute("DELETE FROM api_token WHERE kind='oauth' AND (token_hash=?1 OR refresh_hash=?1)", [key])?;
                Ok(())
            })
            .await?;
    }
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Personal {
    name: String,
    #[serde(default)]
    write: bool,
    expires_days: Option<i64>,
}
pub async fn personal(
    State(app): State<App>,
    Owner(c): Owner,
    payload: std::result::Result<Json<Personal>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>> {
    if !app.cfg.mcp {
        return Err(Error::missing());
    }
    let Json(form) = payload.map_err(|_| Error::bad("Check the token name, access and expiry."))?;
    let name = form.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(Error::bad("Give the token a name."));
    }
    let days = form.expires_days.unwrap_or(90);
    if !(0..=3650).contains(&days) {
        return Err(Error::bad("Choose an expiry."));
    }
    app.db
        .write(move |db| {
            let user = c.active_owner(db)?;
            let value = format!("fu_pat_{}", token());
            db.execute(
                "INSERT INTO api_token(user_id,kind,name,scope,token_hash,created_at,expires_at) VALUES(?,'personal',?,?,?,?,?)",
                params![user, name, scope(form.write), digest(&value), now(), (days > 0).then(|| now() + Duration::days(days))],
            )?;
            let id = db.last_insert_rowid();
            log(db, user, "token_created", &name, None, c.actor())?;
            Ok(Json(json!({"success":true,"id":id,"token":value})))
        })
        .await
}
pub async fn remove(
    State(app): State<App>,
    Owner(c): Owner,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    app.db
        .write(move |db| {
            let user = c.active_owner(db)?;
            let name: String = db.query_row(
                "DELETE FROM api_token WHERE id=? AND user_id=? RETURNING coalesce(name,'App')",
                params![id, user],
                |r| r.get(0),
            )?;
            log(db, user, "access_revoked", &name, None, c.actor())?;
            Ok(Json(json!({"success":true})))
        })
        .await
}

#[derive(Clone)]
pub struct Grant {
    pub user: i64,
    pub name: String,
    pub rights: String,
    pub base: String,
    pub hash: String,
    pub ip: std::net::IpAddr,
}

impl Grant {
    pub fn check(&self, db: &Connection) -> Result<()> {
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM api_token WHERE token_hash=? AND user_id=?
            AND (expires_at IS NULL OR expires_at>?))",
            params![self.hash, self.user, now()],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::login());
        }
        Ok(())
    }
    pub fn allows(&self, write: bool) -> bool {
        self.rights
            .split_whitespace()
            .any(|s| s == if write { WRITE } else { READ })
    }
}

pub async fn bearer(app: &App, h: &HeaderMap, client: Client) -> Result<Option<Grant>> {
    let base = client.base;
    let Some((s, value)) = auth::get(h, "authorization").and_then(|v| v.split_once(' ')) else {
        return Ok(None);
    };
    if !s.eq_ignore_ascii_case("bearer") || value.is_empty() {
        return Ok(None);
    }
    let hash = digest(value.trim());
    app.db
        .run(move |db| {
            let grant = db
                .query_row(
                    "SELECT user_id,coalesce(name,'App'),scope,resource,last_used_at FROM api_token
            WHERE token_hash=? AND (expires_at IS NULL OR expires_at>?)",
                    params![hash, now()],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<Time>>(4)?,
                        ))
                    },
                )
                .optional()?;
            let Some((user, name, rights, resource, used)) = grant else {
                return Ok(None);
            };
            if resource.is_some_and(|v| !valid_target(&base, &v)) {
                return Ok(None);
            }
            if used.is_none_or(|t| t < now() - Duration::minutes(1)) {
                db.execute(
                    "UPDATE api_token SET last_used_at=? WHERE token_hash=?",
                    params![now(), hash],
                )?;
            }
            Ok(Some(Grant {
                user,
                name,
                rights,
                base,
                hash,
                ip: client.ip,
            }))
        })
        .await
}
