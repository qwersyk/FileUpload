use crate::{
    App, Error, Result,
    auth::{self, Client, Owner},
    config::MB,
    db::{Time, iso, log, now, reserve_attempt},
    items,
};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode as Status,
    response::{IntoResponse, Response},
};
use rand::{Rng, rngs::OsRng};
use rusqlite::{Connection, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};
use time::{
    OffsetDateTime, SignedDuration as Duration, format_description::well_known::Rfc3339,
    macros::format_description,
};

const SELECT: &str = "SELECT s.*, EXISTS(SELECT 1 FROM star WHERE share_id=s.id) AS starred,
    (SELECT COUNT(*) FROM upload u WHERE u.session_id=s.id AND
    (u.expires_at IS NULL OR u.expires_at>datetime('now'))) AS items FROM upload_session s";
const RESERVED: &[&str] = &[
    "admin",
    "login",
    "logout",
    "static",
    "api",
    "mcp",
    "oauth",
    "healthz",
    "robots",
    "favicon",
    "well-known",
];
const GROUPS: &[&str] = &["image", "video", "audio", "document", "archive", "code"];

// Old databases can contain one-character or longer codes. Keep those links
// reachable while matching the 2–10 character limit of the share form for new ones.
pub fn existing_code(s: &str) -> bool {
    ((2..=32).contains(&s.len()) || (s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric()))
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        && !RESERVED.contains(&s.to_ascii_lowercase().as_str())
}

fn make_code(n: usize) -> String {
    const CHARS: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ";
    (0..n)
        .map(|_| CHARS[OsRng.gen_range(0..CHARS.len())] as char)
        .collect()
}

pub fn expiry(data: &Value, current: Option<Time>) -> Result<Option<Time>> {
    if let Some(raw) = data.get("expires_at") {
        if raw.is_null() || raw == "" {
            return Ok(None);
        }
        let s = raw.as_str().unwrap_or_default();
        let legacy = format_description!(
            version = 2,
            "[year]-[month]-[day]T[hour]:[minute]:[second][optional [.[subsecond]]]"
        );
        let dt = OffsetDateTime::parse(s, &Rfc3339)
            .ok()
            .and_then(OffsetDateTime::checked_to_utc)
            .map(|t| Time::new(t.date(), t.time()))
            .or_else(|| Time::parse(s, legacy).ok())
            .ok_or_else(|| Error::bad("Enter a valid expiry date."))?;
        return Ok(Some(dt));
    }
    if let Some(raw) = data.get("expires_hours") {
        if raw.is_null() || raw == "" {
            return Ok(None);
        }
        let hours = raw
            .as_f64()
            .or_else(|| raw.as_str()?.parse().ok())
            .filter(|h| *h > 0. && *h <= 87600.)
            .ok_or_else(|| Error::bad("Enter a valid number of hours."))?;
        return Ok(Some(
            now() + Duration::seconds((hours * 3600.).ceil() as i64),
        ));
    }
    Ok(current)
}

fn optional_text(raw: &Value, n: usize) -> Result<Option<String>> {
    if raw.is_null() {
        return Ok(None);
    }
    let s = raw
        .as_str()
        .ok_or_else(|| Error::bad("Expected text."))?
        .trim();
    if s.chars().count() > n || s.contains('\0') {
        return Err(Error::bad(format!("Use up to {n} characters.")));
    }
    Ok((!s.is_empty()).then(|| s.to_owned()))
}

pub async fn prepare(app: &App, mut data: Value) -> Result<Value> {
    let obj = data
        .as_object_mut()
        .ok_or_else(|| Error::bad("Invalid share settings."))?;
    obj.remove("pin_hash");
    if let Some(raw) = obj.remove("pin_code")
        && let Some(s) = optional_text(&raw, 64)?
    {
        if s.chars().count() < 4 {
            return Err(Error::bad("Use at least four characters for the PIN."));
        }
        obj.insert("pin_hash".into(), Value::String(app.hash(s).await?));
    }
    Ok(data)
}

#[derive(Clone)]
pub struct Share {
    pub id: i64,
    pub owner: i64,
    pub code: String,
    pub color: Option<String>,
    pub name: Option<String>,
    pub note: Option<String>,
    pub pin: Option<String>,
    pub created: Time,
    pub expires: Option<Time>,
    pub active: bool,
    pub upload: bool,
    pub download: bool,
    pub private: bool,
    pub types: String,
    pub starred: bool,
    pub max_size: Option<i64>,
    pub max_files: Option<i64>,
    pub max_downloads: Option<i64>,
    pub downloads: i64,
    pub bytes: i64,
    pub count: i64,
}

impl Share {
    fn row(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get("id")?,
            color: r.get("color")?,
            owner: r.get("user_id")?,
            code: r.get("short_code")?,
            name: r.get("custom_name")?,
            note: r.get("note")?,
            pin: r.get("pin_code")?,
            created: r.get("created_at")?,
            expires: r.get("expires_at")?,
            active: r.get("is_active")?,
            private: r.get("admin_only")?,
            upload: r.get("allow_upload")?,
            download: r.get("allow_download")?,
            types: r
                .get::<_, Option<String>>("allowed_file_types")?
                .unwrap_or_else(|| "any".into()),
            starred: r.get("starred")?,
            max_size: r.get("max_size_mb")?,
            max_files: r.get("max_files")?,
            max_downloads: r.get("max_downloads")?,
            downloads: r.get("download_count")?,
            bytes: r.get("current_size")?,
            count: r.get("items")?,
        })
    }
    pub fn by_code(db: &Connection, code: &str) -> Result<Self> {
        Ok(db.query_row(&format!("{SELECT} WHERE s.short_code=?"), [code], Self::row)?)
    }
    pub fn owned(db: &Connection, id: i64, user: i64) -> Result<Self> {
        let s = db.query_row(&format!("{SELECT} WHERE s.id=?"), [id], Self::row)?;
        if s.owner != user {
            return Err(Error::forbidden());
        }
        Ok(s)
    }
    pub fn list(db: &Connection, user: i64) -> Result<Vec<Self>> {
        let mut stmt = db.prepare(&format!(
            "{SELECT} WHERE s.user_id=? ORDER BY s.created_at DESC,s.id DESC"
        ))?;
        Ok(stmt
            .query_map([user], Self::row)?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn stats(db: &Connection, user: i64) -> Result<Value> {
        let all = Self::list(db, user)?;
        Ok(
            json!({"shares":all.len(),"active_shares":all.iter().filter(|s|s.state()=="active").count(),
            "downloads":all.iter().map(|s|s.downloads).sum::<i64>(),"items":all.iter().map(|s|s.count).sum::<i64>(),
            "bytes":all.iter().map(|s|s.bytes).sum::<i64>()}),
        )
    }
    pub fn create(db: &Connection, user: i64, data: &Value, length: usize) -> Result<Self> {
        let custom = optional_text(data.get("custom_code").unwrap_or(&data["code"]), 10)?;
        if custom
            .as_deref()
            .is_some_and(|s| s.len() < 2 || !existing_code(s))
        {
            return Err(Error::bad(
                "Choose another code. Use 2–10 letters, numbers, - or _.",
            ));
        }
        for _ in 0..16 {
            let code = custom.clone().unwrap_or_else(|| make_code(length));
            if !existing_code(&code) {
                continue;
            }
            let inserted = db.execute(
                "INSERT INTO upload_session(short_code,user_id,created_at,is_active,admin_only,
                 allow_upload,allow_download,current_size,download_count,allowed_file_types)
                 VALUES(?,?,?,1,0,1,1,0,0,'any') ON CONFLICT(short_code) DO NOTHING",
                params![code, user, now()],
            )?;
            if inserted == 1 {
                let mut share = Self::by_code(db, &code)?;
                share.edit(db, data)?;
                return Ok(share);
            }
            if custom.is_some() {
                return Err(Error::bad("That code is already taken."));
            }
        }
        Err(Error::busy())
    }
    pub fn edit(&mut self, db: &Connection, data: &Value) -> Result<()> {
        for flag in ["remove_pin", "reset_downloads"] {
            if data.get(flag).is_some_and(|value| !value.is_boolean()) {
                return Err(Error::bad("Expected true or false."));
            }
        }
        if let Some(v) = data.get("custom_name").or_else(|| data.get("name")) {
            self.name = optional_text(v, 100)?
        }
        if let Some(v) = data.get("color") {
            self.color = optional_text(v, 12)?;
            if self.color.as_deref().is_some_and(|s| {
                !matches!(s, "blue" | "orange" | "green" | "violet" | "rose" | "teal")
            }) {
                return Err(Error::bad("Unknown folder color."));
            }
        }
        if let Some(v) = data.get("note") {
            self.note = optional_text(v, 500)?
        }
        for (key, field) in [
            ("admin_only", &mut self.private),
            ("allow_upload", &mut self.upload),
            ("allow_download", &mut self.download),
            ("is_active", &mut self.active),
        ] {
            if let Some(v) = data.get(key) {
                *field = v
                    .as_bool()
                    .ok_or_else(|| Error::bad("Expected true or false."))?
            }
        }
        if !self.private && !self.upload && !self.download {
            return Err(Error::bad("Allow downloads, uploads or both."));
        }
        for (key, field) in [
            ("max_size_mb", &mut self.max_size),
            ("max_files", &mut self.max_files),
            ("max_downloads", &mut self.max_downloads),
        ] {
            if let Some(v) = data.get(key) {
                *field = if v.is_null() || v == "" {
                    None
                } else {
                    Some(
                        v.as_i64()
                            .or_else(|| v.as_str()?.parse().ok())
                            .filter(|n| (1..=2_000_000_000).contains(n))
                            .ok_or_else(|| Error::bad("Limits must be positive whole numbers."))?,
                    )
                };
            }
        }
        if let Some(v) = data.get("allowed_file_types") {
            let raw = if let Some(a) = v.as_array() {
                a.iter()
                    .map(|g| g.as_str().unwrap_or("?"))
                    .collect::<Vec<_>>()
                    .join(",")
            } else if v.is_null() {
                "any".to_owned()
            } else {
                v.as_str()
                    .ok_or_else(|| Error::bad("Unknown file group."))?
                    .to_owned()
            };
            let mut types = Vec::new();
            for g in raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "any")
            {
                if !GROUPS.contains(&g) {
                    return Err(Error::bad("Unknown file group."));
                }
                if !types.contains(&g) {
                    types.push(g)
                }
            }
            self.types = if types.is_empty() {
                "any".into()
            } else {
                types.join(",")
            };
        }
        self.expires = expiry(data, self.expires)?;
        if data["reset_downloads"] == true {
            self.downloads = 0
        }
        if data["remove_pin"] == true || data.get("pin_hash").is_some() {
            self.pin = if data["remove_pin"] == true {
                None
            } else {
                data["pin_hash"].as_str().map(str::to_owned)
            };
            db.execute("DELETE FROM unlocked WHERE share_id=?", [self.id])?;
            db.execute(
                "DELETE FROM rate_limit WHERE key=? OR key GLOB ?",
                params![
                    format!("pin-share:{}", self.id),
                    format!("pin:{}:*", self.id)
                ],
            )?;
        }
        db.execute(
            "UPDATE upload_session SET custom_name=?,color=?,note=?,pin_code=?,is_active=?,admin_only=?,
            allow_upload=?,allow_download=?,max_files=?,max_size_mb=?,max_downloads=?,allowed_file_types=?,
            expires_at=?,download_count=? WHERE id=?",
            params![
                self.name,
                self.color,
                self.note,
                self.pin,
                self.active,
                self.private,
                self.upload,
                self.download,
                self.max_files,
                self.max_size,
                self.max_downloads,
                self.types,
                self.expires,
                self.downloads,
                self.id
            ],
        )?;
        Ok(())
    }
    pub fn state(&self) -> &'static str {
        if !self.active {
            "paused"
        } else if self.expires.is_some_and(|t| t <= now()) {
            "expired"
        } else if self.max_downloads.is_some_and(|n| self.downloads >= n) {
            "exhausted"
        } else {
            "active"
        }
    }
    pub fn allows_trusted_html(&self) -> bool {
        self.private || !self.upload
    }
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.code)
    }
    pub fn url(&self, base: &str) -> String {
        format!("{base}/{}", self.code)
    }
    pub fn info(&self, base: &str) -> Value {
        json!({"id":self.id,"code":self.code,"name":self.name,"color":self.color,"note":self.note,"url":self.url(base),
            "state":self.state(),"is_active":self.active,"has_pin":self.pin.is_some(),"admin_only":self.private,
            "created_at":iso(self.created),"expires_at":self.expires.map(iso),"allow_upload":self.upload,
            "allow_download":self.download,"allowed_file_types":self.types,"max_files":self.max_files,
            "max_size_mb":self.max_size,"max_downloads":self.max_downloads,"items":self.count,
            "bytes":self.bytes,"download_count":self.downloads,"starred":self.starred})
    }
    pub fn remove(&self, db: &Connection) -> Result<()> {
        db.execute("DELETE FROM upload WHERE session_id=?", [self.id])?;
        db.execute("DELETE FROM star WHERE share_id=?", [self.id])?;
        db.execute("DELETE FROM upload_session WHERE id=?", [self.id])?;
        Ok(())
    }
    pub fn room(&self, size: i64, extra: i64) -> Result<()> {
        if self.max_files.is_some_and(|n| self.count + extra > n) {
            return Err(Error::bad("This share has reached its item limit."));
        }
        if self
            .max_size
            .is_some_and(|n| self.bytes + size > n * MB as i64)
        {
            return Err(Error::bad("This would exceed the share's size limit."));
        }
        Ok(())
    }
}

pub struct Access {
    pub share: Share,
    pub owner: bool,
    pub needs_pin: bool,
    pub needs_login: bool,
}
impl Access {
    pub fn load(db: &Connection, c: &Client, code: &str) -> Result<Self> {
        let share = Share::by_code(db, code)?;
        let owner = c.user.as_ref().is_some_and(|u| u.id == share.owner);
        let needs_login = share.private && !owner;
        let needs_pin = share.state() == "active"
            && share.pin.is_some()
            && !owner
            && !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM unlocked
           JOIN browser USING(token_hash) WHERE token_hash=? AND share_id=? AND expires_at>?)",
                params![c.session, share.id, now()],
                |r| r.get::<_, bool>(0),
            )?;
        Ok(Self {
            share,
            owner,
            needs_login,
            needs_pin,
        })
    }
    pub fn limited(&self) -> bool {
        !self.owner && self.share.max_downloads.is_some()
    }

    pub fn check(&self, write: bool) -> Result<()> {
        if self.needs_pin {
            return Err(Error::forbidden());
        }
        self.permission(write)
    }
    pub fn permission(&self, write: bool) -> Result<()> {
        if self.owner {
            return Ok(());
        }
        if self.needs_login {
            return Err(Error::forbidden());
        }
        if self.share.state() != "active" {
            return Err(Error::closed());
        }
        if !(if write {
            self.share.upload
        } else {
            self.share.download
        }) {
            return Err(Error::forbidden());
        }
        Ok(())
    }
    pub fn payload(&self, db: &Connection, base: &str) -> Result<Value> {
        if self.needs_login {
            return Err(Error::forbidden());
        }
        let s = &self.share;
        let view = self.check(false).is_ok();
        let add = self.check(true).is_ok();
        let share = if self.owner {
            s.info(base)
        } else {
            // Explicit guest fields keep future dashboard settings private by default.
            let mut public = json!({
                "code": s.code, "url": s.url(base), "has_pin": s.pin.is_some(), "state": s.state(),
                "allow_download": s.download, "allow_upload": s.upload
            });
            if view || add {
                public["name"] = json!(s.name);
                public["note"] = json!(s.note);
                public["expires_at"] = json!(s.expires.map(iso));
                public["allowed_file_types"] = json!(s.types);
                public["max_files"] = json!(s.max_files);
                public["max_size_mb"] = json!(s.max_size);
            }
            if view {
                public["items"] = json!(s.count);
                public["bytes"] = json!(s.bytes);
                public["download_count"] = json!(s.downloads);
                public["max_downloads"] = json!(s.max_downloads);
            }
            public
        };
        let limited = view && self.limited();
        let uploads = if view {
            items::list(db, s.id)?
                .into_iter()
                .map(|u| {
                    if limited {
                        u.metadata(&s.code)
                    } else {
                        u.info(s, self.owner)
                    }
                })
                .collect()
        } else {
            vec![]
        };
        let mut result = json!({
            "share": share,
            "access": {
                "owner": self.owner, "state": s.state(), "needs_pin": self.needs_pin,
                "needs_login": self.needs_login, "can_view": view, "can_upload": add, "limited": limited
            }
        });
        result["uploads"] = Value::Array(uploads);
        Ok(result)
    }
}

pub async fn info(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Path(code): Path<String>,
) -> Result<Json<Value>> {
    app.db
        .run(move |db| Ok(Json(Access::load(db, &c, &code)?.payload(db, &c.base)?)))
        .await
}

#[derive(Deserialize)]
pub struct Pin {
    pin: String,
}

pub async fn unlock(app: &App, c: &mut Client, code: &str, pin: String) -> Result<Option<String>> {
    let code = code.to_owned();
    let share = app.db.run(move |db| Share::by_code(db, &code)).await?;
    if share.private {
        return Err(Error::forbidden());
    }
    if share.state() != "active" {
        return Err(Error::closed());
    }
    let Some(hash) = share.pin else {
        return Ok(None);
    };
    let key = format!("pin:{}:{}", share.id, c.ip);
    let shared = format!("pin-share:{}", share.id);
    // Reserve both slots before hashing, so parallel attempts share one budget.
    let (key, shared) = app
        .db
        .write(move |db| {
            reserve_attempt(db, &key, 10, 600)?;
            reserve_attempt(db, &shared, 200, 3600)?;
            Ok((key, shared))
        })
        .await?;
    if !app.check(pin, hash.clone()).await? {
        return Err(Error::new(Status::FORBIDDEN, "Incorrect PIN."));
    }
    let old = c.session.clone();
    let raw = app
        .db
        .write(move |db| {
            let (value, session) = if let Some(s) = old {
                (None, s)
            } else {
                let raw = auth::session(db, None, None)?;
                let h = auth::digest(&raw);
                (Some(raw), h)
            };
            if db.execute(
                "INSERT OR REPLACE INTO unlocked(token_hash,share_id)
             SELECT ?,id FROM upload_session WHERE id=? AND pin_code=?",
                params![session, share.id, hash],
            )? != 1
            {
                return Err(Error::forbidden());
            }
            db.execute("DELETE FROM rate_limit WHERE key=?", [key])?;
            db.execute(
                "UPDATE rate_limit SET count=max(0,count-1) WHERE key=?",
                [shared],
            )?;
            Ok(value)
        })
        .await?;
    if let Some(s) = raw.as_ref() {
        c.session = Some(auth::digest(s))
    }
    Ok(raw)
}

pub async fn pin(
    State(app): State<App>,
    Extension(mut c): Extension<Client>,
    Path(code): Path<String>,
    Json(data): Json<Pin>,
) -> Result<Response> {
    let mut res = Json(json!({"success":true})).into_response();
    if let Some(raw) = unlock(&app, &mut c, &code, data.pin).await? {
        auth::set_cookie(&mut res, "fu", &raw, c.secure)
    }
    Ok(res)
}

pub async fn create(
    State(app): State<App>,
    Owner(c): Owner,
    Json(data): Json<Value>,
) -> Result<Json<Value>> {
    let data = prepare(&app, data).await?;
    let len = app.cfg.code_length;
    app.db
        .write(move |db| {
            let s = Share::create(db, c.active_owner(db)?, &data, len)?;
            log(
                db,
                s.owner,
                "share_created",
                s.title(),
                Some(&s.code),
                c.actor(),
            )?;
            Ok(Json(json!({"success":true,"session":s.info(&c.base)})))
        })
        .await
}

pub async fn get(
    State(app): State<App>,
    Owner(c): Owner,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    app.db
        .run(move |db| {
            Ok(Json(
                json!({"success":true,"session":Share::owned(db,id,c.owner()?)?.info(&c.base)}),
            ))
        })
        .await
}

pub async fn update(
    State(app): State<App>,
    Owner(c): Owner,
    Path((id, op)): Path<(i64, String)>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>> {
    let data = if op == "edit" {
        prepare(&app, body.ok_or_else(|| Error::bad("Missing settings."))?.0).await?
    } else {
        body.map(|b| b.0).unwrap_or_default()
    };
    let deleted = op == "delete";
    let response = app
        .db
        .write(move |db| {
            let mut s = Share::owned(db, id, c.active_owner(db)?)?;
            let action = match op.as_str() {
                "star" => {
                    let starred = data["starred"]
                        .as_bool()
                        .ok_or_else(|| Error::bad("Select a star state."))?;
                    if starred {
                        db.execute("INSERT OR IGNORE INTO star VALUES(?)", [id])?;
                    } else {
                        db.execute("DELETE FROM star WHERE share_id=?", [id])?;
                    }
                    return Ok(Json(json!({"success":true,"starred":starred})));
                }
                "delete" => {
                    s.remove(db)?;
                    "share_deleted"
                }
                "toggle" => {
                    s.active = !s.active;
                    db.execute(
                        "UPDATE upload_session SET is_active=? WHERE id=?",
                        params![s.active, id],
                    )?;
                    if s.active {
                        "share_resumed"
                    } else {
                        "share_paused"
                    }
                }
                "edit" => {
                    s.edit(db, &data)?;
                    "share_updated"
                }
                _ => return Err(Error::missing()),
            };
            log(db, s.owner, action, s.title(), Some(&s.code), c.actor())?;
            Ok(Json(
                json!({"success":true,"is_active":s.active,"session":s.info(&c.base)}),
            ))
        })
        .await?;
    if deleted {
        app.remove_garbage().await?
    }
    Ok(response)
}
