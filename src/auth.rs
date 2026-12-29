use crate::{
    App, Config, Error, Result,
    db::{log, now},
    pages,
};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Extension, Form, Json,
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{HeaderMap, StatusCode as Status, header, request::Parts, uri::Authority},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::{RngCore, rngs::OsRng};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256, Sha512};
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};
use subtle::ConstantTimeEq;
use time::SignedDuration as Duration;
use tokio::sync::Semaphore;

pub fn token() -> String {
    let mut bytes = [0; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}
pub fn digest(s: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(s.as_ref()))
}

fn password_hash(s: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(s.as_bytes(), &salt)
        .map_err(Error::internal)?
        .to_string())
}

// Read existing Werkzeug hashes without storing or exporting plaintext.
fn verify(secret: &str, encoded: &str) -> bool {
    if encoded.starts_with("$argon2id$") {
        return PasswordHash::new(encoded).is_ok_and(|hash| {
            Argon2::default()
                .verify_password(secret.as_bytes(), &hash)
                .is_ok()
        });
    }
    let parts: Vec<_> = encoded.split('$').collect();
    let [algorithm, salt, raw] = parts.as_slice() else {
        return false;
    };
    let Ok(expected) = hex::decode(raw) else {
        return false;
    };
    if !(32..=64).contains(&expected.len()) {
        return false;
    }
    let mut out = vec![0; expected.len()];
    let params: Vec<_> = algorithm.split(':').collect();
    match params.as_slice() {
        ["scrypt", n, r, p] => {
            let (Ok(n), Ok(r), Ok(p)) = (n.parse::<u32>(), r.parse::<u32>(), p.parse::<u32>())
            else {
                return false;
            };
            if !n.is_power_of_two() || n > 131072 || r > 8 || p > 4 {
                return false;
            }
            let Ok(opts) = scrypt::Params::new(n.ilog2() as u8, r, p, out.len()) else {
                return false;
            };
            if scrypt::scrypt(secret.as_bytes(), salt.as_bytes(), &opts, &mut out).is_err() {
                return false;
            }
        }
        ["pbkdf2", hash, it] => {
            let Ok(n) = it.parse::<u32>() else {
                return false;
            };
            if !(1..=5_000_000).contains(&n) {
                return false;
            }
            match *hash {
                "sha256" => {
                    pbkdf2::pbkdf2_hmac::<Sha256>(secret.as_bytes(), salt.as_bytes(), n, &mut out)
                }
                "sha512" => {
                    pbkdf2::pbkdf2_hmac::<Sha512>(secret.as_bytes(), salt.as_bytes(), n, &mut out)
                }
                _ => return false,
            }
        }
        _ => return false,
    }
    out.ct_eq(&expected).into()
}

pub fn initialize(db: &Connection, cfg: &mut Config) -> Result<String> {
    let password = cfg.password.take();
    if needs_owner(db)? {
        validate_name(&cfg.admin)?;
        let generated = password.is_none();
        let password = password.unwrap_or_else(|| token()[..24].to_owned());
        validate_password(&password)?;
        let created = db.execute(
            "INSERT INTO user(username,password_hash) SELECT ?,? WHERE NOT EXISTS (SELECT 1 FROM user)",
            params![cfg.admin, password_hash(&password)?],
        )?;
        if generated && created == 1 {
            eprintln!("Username: {}\nPassword: {password}", cfg.admin);
        }
    }
    password_hash(&token())
}

fn needs_owner(db: &Connection) -> Result<bool> {
    Ok(db.query_row("SELECT NOT EXISTS(SELECT 1 FROM user)", [], |r| r.get(0))?)
}
fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 80 || name.chars().any(char::is_control) {
        return Err(Error::bad("Choose a username of up to 80 bytes."));
    }
    Ok(())
}

fn validate_password(pass: &str) -> Result<()> {
    if pass.chars().count() < 10 || pass.len() > 1024 {
        return Err(Error::bad(
            "Use a password of at least 10 characters and at most 1,024 bytes.",
        ));
    }
    Ok(())
}

pub async fn blocking<T: Send + 'static>(
    gate: Arc<Semaphore>,
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let permit = gate.acquire_owned().await.map_err(Error::internal)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        f()
    })
    .await?
}

impl App {
    pub async fn hash(&self, s: String) -> Result<String> {
        blocking(self.crypto.clone(), move || password_hash(&s)).await
    }
    pub async fn check(&self, s: String, h: String) -> Result<bool> {
        if s.len() > 1024 {
            return Ok(false);
        }
        blocking(self.crypto.clone(), move || Ok(verify(&s, &h))).await
    }
    pub async fn check_password(&self, client: &Client, secret: String) -> Result<String> {
        let id = client.owner()?;
        let key = format!("password:{id}:{}", client.ip);
        self.db.throttle(key.clone(), 5, 600).await?;
        let hash = self
            .db
            .run(move |db| {
                Ok(
                    db.query_row("SELECT password_hash FROM user WHERE id=?", [id], |r| {
                        r.get::<_, String>(0)
                    })?,
                )
            })
            .await?;
        if !self.check(secret, hash.clone()).await? {
            return Err(Error::new(Status::FORBIDDEN, "Incorrect password."));
        }
        self.reset_attempts(key).await?;
        Ok(hash)
    }
    pub async fn reset_attempts(&self, key: String) -> Result<()> {
        self.db
            .run(move |db| {
                db.execute("DELETE FROM rate_limit WHERE key=?", [key])?;
                Ok(())
            })
            .await
    }
}

#[derive(Clone)]
pub struct User {
    pub id: i64,
    pub name: String,
}
#[derive(Clone)]
pub struct Client {
    pub user: Option<User>,
    pub session: Option<String>,
    pub ip: IpAddr,
    pub base: String,
    pub passkeys: Option<String>,
    pub secure: bool,
}
impl Client {
    pub fn owner(&self) -> Result<i64> {
        self.user.as_ref().map(|u| u.id).ok_or_else(Error::login)
    }
    pub fn username(&self) -> &str {
        self.user.as_ref().map_or("visitor", |u| u.name.as_str())
    }
    pub fn actor(&self) -> (&str, IpAddr) {
        (self.username(), self.ip)
    }
    pub fn active_owner(&self, db: &Connection) -> Result<i64> {
        let id = self.owner()?;
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM browser WHERE token_hash=? AND user_id=? AND expires_at>?)",
            params![self.session, id, now()],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::login());
        }
        Ok(id)
    }
}

pub struct Owner(pub Client);
impl FromRequestParts<App> for Owner {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, _: &App) -> Result<Self> {
        let c = parts.extensions.get::<Client>().ok_or_else(Error::login)?;
        c.owner()?;
        Ok(Self(c.clone()))
    }
}

pub fn get<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name)?.to_str().ok()
}
pub fn cookie(h: &HeaderMap, name: &str) -> Option<String> {
    get(h, "cookie")?
        .split(';')
        .filter_map(|s| s.trim().split_once('='))
        .find(|(k, v)| *k == name && v.len() == 43)
        .map(|(_, v)| digest(v))
}
pub fn set_cookie(res: &mut Response, name: &str, value: &str, secure: bool) {
    let flag = if secure { "; Secure" } else { "" };
    let expiry = if value.is_empty() { "; Max-Age=0" } else { "" };
    let raw = format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax{flag}{expiry}");
    res.headers_mut().append(
        header::SET_COOKIE,
        raw.parse().expect("server-generated cookie"),
    );
}

fn client_address(req: &Request, hops: usize) -> IpAddr {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|p| p.0.ip())
        .unwrap_or([127, 0, 0, 1].into());
    hops.checked_sub(1)
        .and_then(|i| {
            get(req.headers(), "x-forwarded-for")?
                .rsplit(',')
                .nth(i)?
                .trim()
                .parse()
                .ok()
        })
        .unwrap_or(peer)
}
pub fn bearer_route(path: &str) -> bool {
    matches!(
        path,
        "/mcp" | "/mcp/" | "/oauth/token" | "/oauth/register" | "/oauth/revoke"
    ) || path.starts_with("/.well-known/")
}

pub async fn identify(State(app): State<App>, mut req: Request, next: Next) -> Result<Response> {
    let headers = req.headers();
    let host = get(headers, "host")
        .unwrap_or("localhost")
        .to_ascii_lowercase();
    let authority: Authority = host.parse().map_err(|_| Error::bad("Invalid host"))?;
    if authority.as_str().contains('@') {
        return Err(Error::bad("Invalid host"));
    }
    let cfg = &app.cfg;
    let trusted = cfg
        .passkey_origins
        .iter()
        .find(|url| url.split_once("://").is_some_and(|(_, h)| h == host))
        .cloned();
    let secure = cfg.secure_cookie
        || trusted
            .as_ref()
            .is_some_and(|url| url.starts_with("https://"));
    let scheme = if secure { "https" } else { "http" };
    let origin = trusted
        .clone()
        .unwrap_or_else(|| format!("{scheme}://{host}"));
    let base = cfg.public_url.clone().unwrap_or_else(|| origin.clone());
    let machine = bearer_route(req.uri().path());
    // Native MCP clients omit Origin. Browser callers must be on this site.
    if matches!(req.uri().path(), "/mcp" | "/mcp/")
        && headers.contains_key("origin")
        && !get(headers, "origin")
            .is_some_and(|v| v == base || cfg.passkey_origins.iter().any(|o| o == v))
    {
        return Err(Error::new(Status::FORBIDDEN, "Unknown client origin."));
    }
    if !machine
        && !req.method().is_safe()
        && (get(headers, "sec-fetch-site").is_some_and(|v| !matches!(v, "same-origin" | "none"))
            || get(headers, "origin").is_some_and(|v| v != origin && v != base))
    {
        return Err(Error::new(Status::FORBIDDEN, "Cross-site request blocked."));
    }
    let mut user = None;
    let mut session = None;
    if !machine && let Some(s) = cookie(headers, "fu") {
        let key = s.clone();
        let found = app
            .db
            .run(move |db| {
                Ok(db
                    .query_row(
                        "SELECT u.id,u.username FROM browser b
            LEFT JOIN user u ON b.user_id=u.id WHERE b.token_hash=? AND b.expires_at>?",
                        params![key, now()],
                        |r| {
                            Ok(match r.get::<_, Option<i64>>(0)? {
                                Some(id) => Some(User {
                                    id,
                                    name: r.get(1)?,
                                }),
                                None => None,
                            })
                        },
                    )
                    .optional()?)
            })
            .await?;
        if let Some(who) = found {
            user = who;
            session = Some(s)
        }
    }
    let ip = client_address(&req, cfg.proxy_hops);
    req.extensions_mut().insert(Client {
        user,
        session,
        ip,
        base,
        passkeys: trusted,
        secure,
    });
    Ok(next.run(req).await)
}

pub fn session(db: &Connection, old: Option<&str>, id: Option<i64>) -> Result<String> {
    if let Some(key) = old {
        db.execute("DELETE FROM browser WHERE token_hash=?", [key])?;
    }
    let raw = token();
    let expiry = now()
        + if id.is_some() {
            Duration::days(7)
        } else {
            Duration::hours(12)
        };
    db.execute(
        "INSERT INTO browser(token_hash,user_id,expires_at) VALUES(?,?,?)",
        params![digest(&raw), id, expiry],
    )?;
    Ok(raw)
}

pub fn safe_next(s: &str) -> &str {
    if s.starts_with('/')
        && !s.starts_with("//")
        && s.is_ascii()
        && !s.contains('\\')
        && !s.bytes().any(|b| b <= 32 || b == 127)
    {
        s
    } else {
        "/admin"
    }
}
pub fn redirect(url: &str) -> Response {
    (Status::FOUND, [(header::LOCATION, url)]).into_response()
}

#[derive(Deserialize)]
pub struct Credentials {
    username: String,
    password: String,
    #[serde(default)]
    next: String,
}

pub async fn login(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    headers: HeaderMap,
    Form(creds): Form<Credentials>,
) -> Result<Response> {
    let next = safe_next(&creds.next);
    let as_json = get(&headers, "accept") == Some("application/json");
    let key = format!("login:{}", c.ip);
    app.db.throttle(key.clone(), 10, 600).await?;
    let name = creds.username.trim().to_owned();
    let known = app
        .db
        .run(move |db| {
            Ok(db
                .query_row(
                    "SELECT id,password_hash FROM user WHERE username=?",
                    [name],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?)
        })
        .await?;
    let hash = known
        .as_ref()
        .map_or_else(|| app.dummy.to_string(), |(_, h)| h.clone());
    let valid = app.check(creds.password, hash).await?;
    let known_id = known.as_ref().map(|(id, _)| *id);
    let Some((id, old_hash)) = known.filter(|_| valid) else {
        if let Some(id) = known_id {
            app.db
                .run(move |db| log(db, id, "login_failed", "", None, ("visitor", c.ip)))
                .await?;
        }
        let msg = "Incorrect username or password.";
        if as_json {
            return Err(Error::new(Status::UNAUTHORIZED, msg));
        }
        return pages::access(
            &c,
            true,
            next,
            creds.username.trim(),
            Some((Status::UNAUTHORIZED, msg)),
        );
    };
    let old = c.session.clone();
    let value = app
        .db
        .write(move |db| {
            if !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM user WHERE id=? AND password_hash=?)",
                params![id, old_hash],
                |r| r.get::<_, bool>(0),
            )? {
                return Err(Error::login());
            }
            db.execute("DELETE FROM rate_limit WHERE key=?", [key])?;
            log(db, id, "login", "", None, (creds.username.trim(), c.ip))?;
            session(db, old.as_deref(), Some(id))
        })
        .await?;
    let mut res = if as_json {
        Json(json!({"next":next})).into_response()
    } else {
        redirect(next)
    };
    set_cookie(&mut res, "fu", &value, c.secure);
    Ok(res)
}

pub async fn logout(State(app): State<App>, Extension(c): Extension<Client>) -> Result<Response> {
    app.db
        .run(move |db| {
            db.execute("DELETE FROM browser WHERE token_hash=?", [c.session])?;
            Ok(())
        })
        .await?;
    let mut res = redirect("/");
    set_cookie(&mut res, "fu", "", c.secure);
    Ok(res)
}

#[derive(Deserialize)]
pub struct Password {
    current: String,
    new: String,
}
pub async fn change_password(
    State(app): State<App>,
    Owner(c): Owner,
    Json(body): Json<Password>,
) -> Result<Response> {
    validate_password(&body.new)?;
    let old = app.check_password(&c, body.current).await?;
    let new = app.hash(body.new).await?;
    let secure = c.secure;
    let cookie = app
        .db
        .write(move |db| {
            let id = c.active_owner(db)?;
            if db.execute(
                "UPDATE user SET password_hash=? WHERE id=? AND password_hash=?",
                params![new, id, old],
            )? != 1
            {
                return Err(Error::login());
            }
            db.execute("DELETE FROM browser WHERE user_id=?", [id])?;
            db.execute("DELETE FROM api_token WHERE user_id=?", [id])?;
            db.execute("DELETE FROM o_auth_code WHERE user_id=?", [id])?;
            log(db, id, "password_changed", "", None, c.actor())?;
            session(db, None, Some(id))
        })
        .await?;
    let mut res = Json(json!({"success":true})).into_response();
    set_cookie(&mut res, "fu", &cookie, secure);
    Ok(res)
}
