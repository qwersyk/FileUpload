use std::{env, fs, net::SocketAddr, path::PathBuf};
use url::Url;

pub const MB: u64 = 1024 * 1024;

#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub database: PathBuf,
    pub uploads: PathBuf,
    pub public_url: Option<String>,
    pub passkey_origins: Vec<String>,
    pub max_upload: u64,
    pub max_text: usize,
    pub code_length: usize,
    pub proxy_hops: usize,
    pub secure_cookie: bool,
    pub mcp: bool,
    pub admin: String,
    pub password: Option<String>,
}

fn var(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn number(key: &str, default: usize, min: usize, max: usize) -> Result<usize, String> {
    let n = var(key).map_or(Some(default), |s| s.parse().ok());
    n.filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{key} must be a whole number between {min} and {max}"))
}

fn enabled(key: &str, default: bool) -> Result<bool, String> {
    let Some(value) = var(key) else {
        return Ok(default);
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!("{key} must be true or false")),
    }
}

fn origin(s: &str) -> Result<String, String> {
    let bad = "Use an HTTP(S) origin with no path, credentials or query string";
    let u = Url::parse(s.trim()).map_err(|_| bad)?;
    if !matches!(u.scheme(), "https" | "http")
        || u.path() != "/"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err(bad.into());
    }
    Ok(u.origin().ascii_serialization())
}

fn database_path(url: Option<String>) -> Result<PathBuf, String> {
    let Some(url) = url else {
        return Ok("instance/fileupload.db".into());
    };
    let path = url
        .strip_prefix("sqlite:///")
        .ok_or("DATABASE_URL must start with sqlite:///")?;
    if path.is_empty() || path.contains(['?', '#']) {
        return Err("Supply a SQLite filename without query parameters".into());
    }
    let db = PathBuf::from(path);
    Ok(if db.is_absolute() {
        db
    } else {
        PathBuf::from("instance").join(db)
    })
}

impl Config {
    pub fn site_url(&self) -> String {
        self.public_url
            .clone()
            .unwrap_or_else(|| format!("http://localhost:{}", self.bind.port()))
    }

    pub fn load() -> Result<Self, String> {
        let host = var("BIND_ADDR").unwrap_or_else(|| "127.0.0.1".into());
        let port = number("PORT", 3000, 1, 65535)?;
        let database = database_path(var("DATABASE_URL"))?;
        let public_url = var("PUBLIC_BASE_URL").as_deref().map(origin).transpose()?;
        let origins = var("PASSKEY_ORIGINS")
            .or_else(|| public_url.clone())
            .or_else(|| fs::read_to_string(database.parent()?.join("passkey-origins.txt")).ok())
            .unwrap_or_else(|| format!("http://localhost:{port}"));
        let passkey_origins: Vec<_> = origins
            .split(',')
            .filter_map(|s| origin(s).ok())
            .filter(|s| {
                s.starts_with("https://")
                    || s == "http://localhost"
                    || s.starts_with("http://localhost:")
            })
            .collect();
        let secure = public_url
            .as_ref()
            .is_some_and(|s| s.starts_with("https://"))
            || (!passkey_origins.is_empty()
                && passkey_origins.iter().all(|s| s.starts_with("https://")));
        Ok(Self {
            bind: format!("{host}:{port}")
                .parse()
                .map_err(|_| "Invalid BIND_ADDR or PORT")?,
            database,
            public_url,
            passkey_origins,
            uploads: var("UPLOAD_FOLDER")
                .unwrap_or_else(|| "uploads".into())
                .into(),
            max_upload: number("MAX_UPLOAD_MB", 500, 1, 1_000_000)? as u64 * MB,
            max_text: number("MAX_TEXT_KB", 1024, 1, 16_384)? * 1024,
            code_length: number("CODE_LENGTH", 10, 4, 32)?,
            proxy_hops: number("TRUST_PROXY", 0, 0, 16)?,
            secure_cookie: enabled("SESSION_COOKIE_SECURE", secure)?,
            mcp: enabled("MCP_ENABLED", true)?,
            admin: var("ADMIN_USERNAME")
                .unwrap_or_else(|| "admin".into())
                .trim()
                .to_owned(),
            password: var("ADMIN_PASSWORD"),
        })
    }
}
