use crate::{
    App, Error, Result,
    auth::Owner,
    db::{Time, iso, log, now},
    shares::{Share, expiry},
};
use axum::{
    Json,
    extract::{Path, State},
};
use rusqlite::{Connection, Row, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;
use url::Url;

pub fn filename(raw: &str) -> String {
    let name: String = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .nfc()
        .filter(|c| {
            !c.is_control()
                && !"<>:\"|?*".contains(*c)
                && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .collect();
    let name = name.trim().trim_matches('.').trim();
    if name.is_empty() {
        return "file".into();
    }
    if name.chars().count() > 180 {
        let start: String = name.chars().take(164).collect();
        if let Some((_, ext)) = name.rsplit_once('.')
            && ext.len() <= 15
        {
            return format!("{start}.{ext}");
        }
        return start;
    }
    name.to_owned()
}

pub fn clean_path(path: &str) -> String {
    let mut result = String::new();
    for piece in path
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !matches!(*s, "" | "." | ".."))
        .take(32)
    {
        let part = filename(piece);
        if result.len() + part.len() > 1000 {
            break;
        }
        if !result.is_empty() {
            result.push('/')
        }
        result.push_str(&part);
    }
    result
}

pub fn safe_url(raw: &str) -> bool {
    raw.len() <= 2048
        && raw.split_once("://").is_some_and(|(scheme, rest)| {
            matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
                && !rest.starts_with(['/', '\\'])
        })
        && !raw.chars().any(|c| c.is_control())
        && Url::parse(raw).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.port() != Some(0)
                && url.username().is_empty()
                && url.password().is_none()
        })
}

pub fn kind(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map_or(String::new(), |(_, s)| s.to_ascii_lowercase());
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "avif" | "heic" | "ico" | "tiff"
        | "svg" => "image",
        "mp4" | "webm" | "mov" | "mkv" | "avi" | "flv" | "m4v" => "video",
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac" | "opus" => "audio",
        "pdf" => "pdf",
        "doc" | "docx" | "rtf" | "odt" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp"
        | "epub" => "document",
        "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "tgz" => "archive",
        "htm" | "html" => "html",
        "txt" | "md" | "mdx" | "csv" | "tsv" | "log" | "rst" | "vtt" | "srt" => "text",
        "js" | "mjs" | "jsx" | "ts" | "tsx" | "py" | "java" | "kt" | "c" | "h" | "cpp" | "hpp"
        | "cs" | "rs" | "go" | "rb" | "php" | "swift" | "sh" | "bash" | "zsh" | "sql" | "css"
        | "scss" | "json" | "yaml" | "yml" | "toml" | "xml" | "ini" | "conf" | "env" | "gradle"
        | "lua" | "vue" | "svelte" => "code",
        _ => "file",
    }
}

pub fn allowed(s: &Share, name: &str) -> Result<()> {
    let group = match kind(name) {
        "text" | "html" | "pdf" => "document",
        k => k,
    };
    if s.types == "any" || s.types.is_empty() || s.types.split(',').any(|g| g.trim() == group) {
        Ok(())
    } else {
        Err(Error::bad(format!(
            "This share accepts only these file types: {}.",
            s.types
        )))
    }
}

pub struct Item {
    pub id: i64,
    pub share: i64,
    pub ty: String,
    pub disk: Option<String>,
    pub name: String,
    pub named: bool,
    pub bytes: i64,
    pub content: String,
    pub created: Time,
    pub expires: Option<Time>,
    pub downloads: i64,
    pub trusted: bool,
}

impl Item {
    pub fn row(r: &Row<'_>) -> rusqlite::Result<Self> {
        let ty: String = r.get("upload_type")?;
        let content: String = r.get::<_, Option<String>>("content")?.unwrap_or_default();
        let title = r
            .get::<_, Option<String>>("original_filename")?
            .filter(|s| !s.is_empty());
        let named = title.is_some();
        let name = title.unwrap_or_else(|| match ty.as_str() {
            "url" => content.chars().take(100).collect(),
            "text" => content
                .trim()
                .lines()
                .next()
                .unwrap_or("Note")
                .chars()
                .take(80)
                .collect(),
            _ => "file".into(),
        });
        let bytes = if ty == "text" {
            r.get("text_size").unwrap_or(content.len() as i64)
        } else {
            r.get::<_, Option<i64>>("file_size")?.unwrap_or(0)
        };
        Ok(Self {
            id: r.get("id")?,
            share: r.get("session_id")?,
            ty,
            disk: r.get("filename")?,
            named,
            name,
            bytes,
            content,
            created: r.get("uploaded_at")?,
            expires: r.get("expires_at")?,
            downloads: r.get("download_count")?,
            trusted: r.get("trusted")?,
        })
    }
    pub fn get(db: &Connection, id: i64) -> Result<Self> {
        Ok(db
            .prepare_cached("SELECT * FROM upload WHERE id=?")?
            .query_row([id], Self::row)?)
    }
    pub fn owned(db: &Connection, id: i64, user: i64) -> Result<Self> {
        Ok(db.query_row(
            "SELECT u.* FROM upload u JOIN upload_session s ON s.id=u.session_id WHERE u.id=? AND s.user_id=?",
            params![id, user],
            Self::row,
        )?)
    }
    pub fn live(&self) -> bool {
        self.expires.is_none_or(|t| t > now())
    }
    pub fn kind(&self) -> &'static str {
        match self.ty.as_str() {
            "url" => "link",
            "text" => "note",
            _ => kind(&self.name),
        }
    }
    pub fn folder(&self) -> &str {
        if self.ty == "file" {
            self.content
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder)
        } else {
            ""
        }
    }
    pub fn path(&self) -> String {
        let name = filename(&self.name);
        let folder = clean_path(self.folder());
        if folder.is_empty() {
            name
        } else {
            format!("{folder}/{name}")
        }
    }
    pub fn file_url(&self, code: &str) -> String {
        let mut path = Url::parse("http://localhost/").expect("fixed URL");
        path.path_segments_mut()
            .unwrap()
            .extend([code, "files"])
            .extend(self.path().split('/'));
        path.path().to_owned()
    }
    pub fn metadata(&self, code: &str) -> Value {
        let id = self.id;
        let name = if self.named {
            self.name.as_str()
        } else {
            match self.ty.as_str() {
                "url" => "Link",
                "text" => "Note",
                _ => "File",
            }
        };
        json!({"id":id,"type":self.ty,"kind":self.kind(),"name":name,
            "folder":self.folder(),"size":self.bytes,"uploaded_at":iso(self.created),"expires_at":self.expires.map(iso),
            "download_url":format!("/{code}/download/{id}")})
    }
    pub fn may_run(&self, share: &Share) -> bool {
        self.trusted && self.kind() == "html" && share.allows_trusted_html()
    }

    pub fn info(&self, share: &Share, owner: bool) -> Value {
        self.describe(&share.code, owner, share.allows_trusted_html())
    }

    fn describe(&self, code: &str, owner: bool, allow_html: bool) -> Value {
        let id = self.id;
        let mut v = self.metadata(code);
        v["name"] = json!(self.name);
        match self.ty.as_str() {
            "url" => {
                if safe_url(&self.content) {
                    v["href"] = json!(self.content)
                }
                v["text"] = json!(self.content);
            }
            "text" => {
                v["text"] = json!(self.content.chars().take(400).collect::<String>());
                v["inline_url"] = json!(format!("/{code}/view/{id}"));
            }
            _ => {
                v["inline_url"] = json!(format!("/{code}/preview/{id}"));
                match self.kind() {
                    "image" => {
                        let ext = self
                            .name
                            .rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        v["thumb_url"] = if matches!(
                            ext.as_str(),
                            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp"
                        ) {
                            json!(format!("/{code}/thumb/{id}"))
                        } else {
                            v["inline_url"].clone()
                        };
                    }
                    "html" => v["open_url"] = json!(self.file_url(code)),
                    _ => {}
                }
            }
        }
        if owner {
            v["downloads"] = json!(self.downloads);
            v["trusted"] = json!(self.trusted);
            v["runs_unsandboxed"] = json!(allow_html && self.trusted && self.kind() == "html");
        }
        v
    }

    pub fn update(
        &self,
        db: &Connection,
        data: &Value,
        share: &Share,
        trust: Option<bool>,
    ) -> Result<Self> {
        if trust.is_some() && self.kind() != "html" {
            return Err(Error::bad("Only HTML pages have a sandbox setting."));
        }
        if trust == Some(true) && !share.allows_trusted_html() {
            return Err(Error::bad(
                "Turn off visitor uploads before trusting a page.",
            ));
        }
        let expiry = expiry(data, self.expires)?;
        let name = if let Some(v) = data.get("name") {
            let raw = v.as_str().unwrap_or_default().trim();
            if raw.is_empty() {
                return Err(Error::bad("Enter a name."));
            }
            if self.ty == "file" {
                let n = filename(raw);
                allowed(share, &n)?;
                n
            } else {
                raw.chars().take(120).collect()
            }
        } else {
            self.name.clone()
        };
        let content = if self.ty == "file" {
            (!self.folder().is_empty()).then(|| format!("{}/{}", clean_path(self.folder()), name))
        } else if data.get("content").is_some() {
            let raw = data["content"].as_str().unwrap_or_default();
            if raw.trim().is_empty() || (self.ty == "url" && !safe_url(raw)) {
                return Err(Error::bad("Enter valid content."));
            }
            Some(raw.to_owned())
        } else {
            Some(self.content.clone())
        };
        // An expiry edit must not pin a generated note title or change its content.
        let title = (self.named || data.get("name").is_some()).then_some(&name);
        let trusted = trust.unwrap_or(self.trusted) && kind(&name) == self.kind();
        db.execute(
            "UPDATE upload SET original_filename=?,content=?,expires_at=?,trusted=? WHERE id=?",
            params![title, content, expiry, trusted, self.id],
        )?;
        Self::get(db, self.id)
    }
    pub fn remove(&self, db: &Connection) -> Result<()> {
        db.execute("DELETE FROM upload WHERE id=?", [self.id])?;
        if self.ty == "file" {
            add_size(db, self.share, -self.bytes)?
        }
        Ok(())
    }
}

pub(crate) fn add_size(db: &Connection, id: i64, delta: i64) -> Result<()> {
    db.execute(
        "UPDATE upload_session SET current_size=max(0,current_size+?) WHERE id=?",
        params![delta, id],
    )?;
    Ok(())
}

// Keep large notes out of list responses. Fetch the full text only on demand.
const SUMMARY: &str =
    "SELECT u.id,u.session_id,u.upload_type,u.filename,u.original_filename,u.file_size,
    CASE WHEN u.upload_type='text' THEN substr(u.content,1,400) ELSE u.content END AS content,
    CASE WHEN u.upload_type='text' THEN length(CAST(u.content AS BLOB)) ELSE 0 END AS text_size,
    u.uploaded_at,u.expires_at,u.download_count,u.trusted FROM upload u";

pub fn list(db: &Connection, id: i64) -> Result<Vec<Item>> {
    let mut query = db.prepare(&format!(
        "{SUMMARY} WHERE u.session_id=? AND (u.expires_at IS NULL OR u.expires_at>?) ORDER BY u.id"
    ))?;
    Ok(query
        .query_map(params![id, now()], Item::row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn library(db: &Connection, user: i64) -> Result<Vec<Value>> {
    let mut query = db.prepare(&format!(
        "SELECT i.*,s.short_code,s.custom_name,(s.admin_only OR NOT s.allow_upload) AS allow_html FROM ({SUMMARY}) i
        JOIN upload_session s ON s.id=i.session_id WHERE s.user_id=? ORDER BY i.uploaded_at DESC,i.id DESC"
    ))?;
    Ok(query
        .query_map([user], |row| {
            let code: String = row.get("short_code")?;
            let item = Item::row(row)?;
            let mut data = item.describe(&code, true, row.get("allow_html")?);
            data["expired"] = json!(!item.live());
            data["share_code"] = json!(code);
            data["share_name"] = json!(row.get::<_, Option<String>>("custom_name")?);
            Ok(data)
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn add_text(
    db: &Connection,
    s: &Share,
    ty: &str,
    data: &Value,
    max_text: usize,
) -> Result<Item> {
    let raw = data[ty].as_str().unwrap_or_default();
    let body = match ty {
        "url" if safe_url(raw.trim()) => raw.trim(),
        "url" => return Err(Error::bad("Enter a valid http:// or https:// link.")),
        "text" if !raw.trim().is_empty() && raw.len() <= max_text => raw,
        "text" => {
            return Err(Error::bad(
                "Add some text or upload a longer note as a file.",
            ));
        }
        _ => return Err(Error::bad("Unknown item type.")),
    };
    let title = data["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(120).collect::<String>());
    s.room(0, 1)?;
    db.execute(
        "INSERT INTO upload(session_id,upload_type,original_filename,file_size,content,uploaded_at,expires_at)
         VALUES(?,?,?,0,?,?,?)",
        params![s.id, ty, title, body, now(), expiry(data, None)?],
    )?;
    Item::get(db, db.last_insert_rowid())
}

pub fn selection(data: &Value) -> Result<BTreeSet<i64>> {
    let ids = data["upload_ids"]
        .as_array()
        .filter(|v| (1..=5000).contains(&v.len()))
        .ok_or_else(|| Error::bad("Choose between 1 and 5,000 items."))?;
    ids.iter()
        .map(|n| {
            n.as_i64()
                .filter(|i| *i > 0)
                .ok_or_else(|| Error::bad("Invalid item ID."))
        })
        .collect()
}

fn move_items(db: &Connection, user: i64, ids: &BTreeSet<i64>, target: i64) -> Result<usize> {
    let mut target = Share::owned(db, target, user)?;
    let mut moved = 0;
    for &id in ids {
        let item = Item::owned(db, id, user)?;
        if item.share == target.id {
            continue;
        }
        let size = if item.ty == "file" {
            allowed(&target, &item.name)?;
            item.bytes
        } else {
            0
        };
        target.room(size, 1)?;
        db.execute(
            "UPDATE upload SET session_id=?,trusted=0 WHERE id=?",
            params![target.id, id],
        )?;
        add_size(db, item.share, -size)?;
        target.count += 1;
        target.bytes += size;
        moved += 1;
    }
    db.execute(
        "UPDATE upload_session SET current_size=? WHERE id=?",
        params![target.bytes, target.id],
    )?;
    Ok(moved)
}

pub async fn edit(
    State(app): State<App>,
    Owner(c): Owner,
    Path(id): Path<i64>,
    Json(data): Json<Value>,
) -> Result<Json<Value>> {
    if data["content"]
        .as_str()
        .is_some_and(|s| s.len() > app.cfg.max_text)
    {
        return Err(Error::limit());
    }
    app.db
        .write(move |db| {
            let user = c.active_owner(db)?;
            let mut trust = data
                .get("trusted")
                .map(|v| {
                    v.as_bool()
                        .ok_or_else(|| Error::bad("Expected true or false for trusted."))
                })
                .transpose()?;
            if let Some(value) = data.get("share_id") {
                let target = value
                    .as_i64()
                    .ok_or_else(|| Error::bad("Choose a destination."))?;
                if move_items(db, user, &BTreeSet::from([id]), target)? > 0 {
                    trust = None;
                }
            }
            let item = Item::owned(db, id, user)?;
            let share = Share::owned(db, item.share, user)?;
            let item = item.update(db, &data, &share, trust)?;
            log(db, user, "edited", &item.name, Some(&share.code), c.actor())?;
            Ok(Json(
                json!({"success":true,"upload":item.info(&share,true)}),
            ))
        })
        .await
}

pub async fn move_many(
    State(app): State<App>,
    Owner(c): Owner,
    Json(data): Json<Value>,
) -> Result<Json<Value>> {
    let ids = selection(&data)?;
    let target = data["share_id"]
        .as_i64()
        .ok_or_else(|| Error::bad("Choose a destination."))?;
    app.db
        .write(move |db| {
            let user = c.active_owner(db)?;
            let moved = move_items(db, user, &ids, target)?;
            log(
                db,
                user,
                "moved",
                &format!("{moved} items"),
                Some(&Share::owned(db, target, user)?.code),
                c.actor(),
            )?;
            Ok(Json(json!({"success":true,"moved":moved})))
        })
        .await
}

pub async fn delete(
    State(app): State<App>,
    Owner(c): Owner,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    delete_many(State(app), Owner(c), Json(json!({"upload_ids":[id]}))).await
}

pub async fn delete_many(
    State(app): State<App>,
    Owner(c): Owner,
    Json(data): Json<Value>,
) -> Result<Json<Value>> {
    let ids = selection(&data)?;
    let count = ids.len();
    app.db
        .write(move |db| {
            let user = c.active_owner(db)?;
            for id in ids {
                Item::owned(db, id, user)?.remove(db)?;
            }
            log(
                db,
                user,
                "deleted",
                &format!("{count} items"),
                None,
                c.actor(),
            )
        })
        .await?;
    app.remove_garbage().await?;
    Ok(Json(json!({"success":true,"deleted":count})))
}
