use crate::{
    App, Error, Result,
    auth::{self, Client},
    db::{log, now},
    items::{self, Item},
    shares::{self, Access, Share, expiry},
};
use axum::{
    Extension, Json,
    extract::{Multipart, Path as Route, State, multipart::Field},
    response::{IntoResponse, Response},
};
use image::{ImageDecoder, ImageFormat, ImageReader, Limits};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    io::Cursor,
    path::{Path, PathBuf},
};
use tempfile::{Builder, TempPath};
use tokio::{fs::File, io::AsyncWriteExt};

pub fn path(root: &Path, disk: &str) -> Option<PathBuf> {
    if disk.contains(['/', '\\', ':', '\0']) || matches!(disk, "" | "." | "..") {
        return None;
    }
    Some(root.join(disk))
}
pub fn thumbnail_path(root: &Path, id: i64, name: &str) -> PathBuf {
    let stem: String = name
        .split('.')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(32)
        .collect();
    root.join(".thumbs").join(format!("{id}-{stem}.webp"))
}

pub async fn thumbnail(app: &App, item: &Item) -> Result<PathBuf> {
    let disk = item.disk.as_deref().ok_or_else(Error::missing)?;
    let source = path(&app.cfg.uploads, disk).ok_or_else(Error::missing)?;
    let dest = thumbnail_path(&app.cfg.uploads, item.id, disk);
    if tokio::fs::try_exists(&dest).await? {
        return Ok(dest);
    }
    auth::blocking(app.previews.clone(), move || {
        // Another request may have finished the same preview while we waited.
        if dest.is_file() {
            return Ok(dest);
        }
        let mut reader = ImageReader::open(source)?.with_guessed_format()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        limits.max_alloc = Some(150_000_000);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(|_| Error::missing())?;
        let (w, h) = decoder.dimensions();
        if u64::from(w) * u64::from(h) > 36_000_000 {
            return Err(Error::missing());
        }
        let orientation = decoder.orientation().ok();
        let mut img = image::DynamicImage::from_decoder(decoder).map_err(|_| Error::missing())?;
        if let Some(o) = orientation {
            img.apply_orientation(o)
        }
        if img.width() > 360 || img.height() > 360 {
            img = img.thumbnail(360, 360);
        }
        let mut temp =
            tempfile::NamedTempFile::new_in(dest.parent().expect("thumbnail directory"))?;
        img.write_to(&mut temp, ImageFormat::WebP)
            .map_err(Error::internal)?;
        temp.persist(&dest).map_err(Error::internal)?;
        Ok(dest)
    })
    .await
}

pub fn qr(url: &str) -> Result<Vec<u8>> {
    let code = qrcode::QrCode::new(url).map_err(Error::internal)?;
    let image = code
        .render::<image::Luma<u8>>()
        .min_dimensions(384, 384)
        .build();
    let mut buffer = Cursor::new(Vec::new());
    image
        .write_to(&mut buffer, ImageFormat::Png)
        .map_err(Error::internal)?;
    Ok(buffer.into_inner())
}

pub struct Staged {
    temp: TempPath,
    name: String,
    relative: String,
    size: i64,
}

impl Staged {
    fn open(root: &Path, name: &str) -> Result<(Self, File)> {
        let tmp = Builder::new()
            .prefix("fu-")
            .rand_bytes(24)
            .tempfile_in(root)?;
        let (file, temp) = tmp.into_parts();
        Ok((
            Self {
                temp,
                name: items::filename(name),
                relative: String::new(),
                size: 0,
            },
            File::from_std(file),
        ))
    }
    pub async fn bytes(app: &App, name: &str, folder: &str, bytes: &[u8]) -> Result<Self> {
        if bytes.len() as u64 > app.cfg.max_upload {
            return Err(Error::limit());
        }
        let (mut staged, mut file) = Self::open(&app.cfg.uploads, name)?;
        file.write_all(bytes).await?;
        file.sync_all().await?;
        staged.size = bytes.len() as i64;
        staged.relative = format!("{folder}/{}", staged.name);
        Ok(staged)
    }
    async fn stream(
        app: &App,
        mut field: Field<'_>,
        share: Option<&Share>,
        prior: i64,
    ) -> Result<Self> {
        let name = field
            .file_name()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::bad("Select a file."))?;
        if let Some(s) = share {
            items::allowed(s, &items::filename(name))?;
        }
        let (mut staged, file) = Self::open(&app.cfg.uploads, name)?;
        let mut out = tokio::io::BufWriter::with_capacity(128 * 1024, file);
        while let Some(chunk) = field.chunk().await? {
            staged.size += chunk.len() as i64;
            if staged.size as u64 > app.cfg.max_upload {
                return Err(Error::limit());
            }
            if let Some(s) = share {
                s.room(prior + staged.size, 0)?;
            }
            out.write_all(&chunk).await?;
        }
        out.flush().await?;
        out.get_ref().sync_all().await?;
        Ok(staged)
    }
    pub fn insert(&self, db: &Connection, s: &Share, data: &Value, trusted: bool) -> Result<Item> {
        let disk = self
            .temp
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(Error::missing)?;
        items::allowed(s, &self.name)?;
        s.room(self.size, 1)?;
        let relative = items::clean_path(&self.relative)
            .rsplit_once('/')
            .map(|(folder, _)| format!("{folder}/{}", self.name));
        db.execute(
            "INSERT INTO upload(session_id,upload_type,filename,original_filename,file_size,content,uploaded_at,expires_at,trusted)
             VALUES(?,'file',?,?,?,?,?,?,?)",
            params![s.id, disk, self.name, self.size, relative, now(), expiry(data,None)?,trusted],
        )?;
        let id = db.last_insert_rowid();
        items::add_size(db, s.id, self.size)?;
        Item::get(db, id)
    }
}

// Until the SQLite commit succeeds every file is a TempPath. A disconnect,
// failed quota check or SQL rollback drops the paths and removes their bytes.
pub async fn save<T: Send + 'static>(
    app: &App,
    files: Vec<Staged>,
    f: impl FnOnce(&Connection, &[Staged]) -> Result<T> + Send + 'static,
) -> Result<T> {
    app.db
        .run(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = f(&tx, &files)?;
            tx.commit()?;
            for file in files {
                file.temp.keep().map_err(Error::internal)?;
            }
            Ok(result)
        })
        .await
}

// A script may supply a PIN before the first file. The browser normally
// unlocks a share in a separate request. Neither path writes unauthorised bytes.
async fn check_pin(
    app: &App,
    c: &mut Client,
    access: Option<&Access>,
    fields: &Value,
) -> Result<Option<String>> {
    let Some(access) = access.filter(|a| a.needs_pin) else {
        return Ok(None);
    };
    let pin = fields["pin"].as_str().ok_or_else(Error::forbidden)?;
    shares::unlock(app, c, &access.share.code, pin.to_owned()).await
}

struct Upload {
    fields: Value,
    files: Vec<Staged>,
    cookie: Option<String>,
}

async fn read_form(
    app: &App,
    mut form: Multipart,
    c: &mut Client,
    access: Option<&Access>,
) -> Result<Upload> {
    let share = access.map(|a| &a.share);
    let mut cookie = None;
    let mut total = 0;
    let mut fields = json!({});
    let mut relative = Vec::new();
    let mut files = Vec::new();
    let mut remaining = app.cfg.max_text + 96 * 1024;
    while let Some(mut f) = form.next_field().await? {
        let key = f.name().unwrap_or("").to_owned();
        if key == "file" {
            if files.len() >= 1000 {
                return Err(Error::bad("Send up to 1,000 files at once."));
            }
            if files.is_empty() {
                cookie = check_pin(app, c, access, &fields).await?;
            }
            if let Some(s) = share {
                s.room(total, files.len() as i64 + 1)?;
            }
            let file = Staged::stream(app, f, share, total).await?;
            total += file.size;
            files.push(file);
            continue;
        }
        if !matches!(
            key.as_str(),
            "relative_path"
                | "settings"
                | "id"
                | "code"
                | "pin"
                | "type"
                | "title"
                | "url"
                | "text"
                | "name"
                | "hours"
                | "expires_hours"
                | "expires_at"
        ) {
            return Err(Error::bad("Unexpected form field."));
        }
        let mut raw = Vec::new();
        while let Some(chunk) = f.chunk().await? {
            remaining = remaining
                .checked_sub(chunk.len())
                .ok_or_else(Error::limit)?;
            raw.extend_from_slice(&chunk);
        }
        let value = String::from_utf8(raw).map_err(|_| Error::bad("Use UTF-8 for text."))?;
        if key == "relative_path" {
            if relative.len() >= 1000 {
                return Err(Error::bad("Too many paths."));
            }
            relative.push(value);
        } else {
            fields[key] = Value::String(value)
        }
    }
    for (file, path) in files.iter_mut().zip(relative) {
        file.relative = path
    }
    if files.is_empty() {
        cookie = check_pin(app, c, access, &fields).await?;
    }
    Ok(Upload {
        fields,
        files,
        cookie,
    })
}

async fn form(
    app: &App,
    req: axum::extract::Request,
    c: &mut Client,
    access: Option<&Access>,
) -> Result<Upload> {
    use axum::extract::FromRequest;
    if auth::get(req.headers(), "content-type")
        .is_some_and(|s| s.starts_with("application/x-www-form-urlencoded"))
    {
        let raw = axum::body::to_bytes(req.into_body(), app.cfg.max_text * 3 + 65536)
            .await
            .map_err(|_| Error::limit())?;
        let data =
            serde_urlencoded::from_bytes::<Value>(&raw).map_err(|_| Error::bad("Invalid form."))?;
        let cookie = check_pin(app, c, access, &data).await?;
        return Ok(Upload {
            fields: data,
            files: vec![],
            cookie,
        });
    }
    let multipart = Multipart::from_request(req, app)
        .await
        .map_err(|_| Error::bad("Send a multipart form."))?;
    read_form(app, multipart, c, access).await
}

fn insert(
    db: &Connection,
    s: &mut Share,
    data: &Value,
    files: &[Staged],
    limit: usize,
    client: &Client,
    trusted: bool,
) -> Result<Vec<Item>> {
    let ty = data["type"].as_str().unwrap_or("file");
    let mut items = Vec::new();
    if ty == "file" {
        if files.is_empty() {
            return Err(Error::bad("Choose a file."));
        }
        for file in files {
            let item = file.insert(db, s, data, trusted)?;
            s.count += 1;
            s.bytes += file.size;
            items.push(item);
        }
    } else {
        if !files.is_empty() {
            return Err(Error::bad("Unexpected file."));
        }
        items.push(items::add_text(db, s, ty, data, limit)?);
        s.count += 1;
    }
    for item in &items {
        log(
            db,
            s.owner,
            "upload",
            &item.name,
            Some(&s.code),
            client.actor(),
        )?
    }
    Ok(items)
}

pub async fn upload(
    State(app): State<App>,
    Route(code): Route<String>,
    Extension(mut c): Extension<Client>,
    req: axum::extract::Request,
) -> Result<Response> {
    let check = c.clone();
    let id = code.clone();
    let access = app.db.run(move |db| Access::load(db, &check, &id)).await?;
    access.permission(true)?;
    let _slot = app
        .transfers
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    let Upload {
        fields: data,
        files,
        cookie,
    } = form(&app, req, &mut c, Some(&access)).await?;
    let secure = c.secure;
    let limit = app.cfg.max_text;
    let mut response = save(&app, files, move |db, files| {
        let mut a = Access::load(db, &c, &code)?;
        if a.owner {
            c.active_owner(db)?;
        }
        a.check(true)?;
        if a.share.id != access.share.id || a.share.created != access.share.created {
            return Err(Error::closed());
        }
        let added = insert(db, &mut a.share, &data, files, limit, &c, a.owner)?;
        let item = &added[0];
        let details = if a.owner || (a.share.download && !a.limited()) {
            item.info(&a.share, a.owner)
        } else if a.share.download {
            item.metadata(&a.share.code)
        } else {
            json!({"id":item.id,"type":item.ty,"kind":item.kind(),"name":item.name,"size":item.bytes})
        };
        Ok(Json(json!({"success":true,"upload_id":item.id,"upload":details,"count":added.len()})).into_response())
    })
    .await?;
    if let Some(raw) = cookie {
        auth::set_cookie(&mut response, "fu", &raw, secure)
    }
    Ok(response)
}

pub async fn quick(
    State(app): State<App>,
    Extension(mut c): Extension<Client>,
    req: axum::extract::Request,
) -> Result<Response> {
    if c.user.is_none() {
        return if auth::get(req.headers(), "accept") == Some("application/json") {
            Err(Error::login())
        } else {
            Ok(auth::redirect("/login"))
        };
    }
    let _slot = app
        .transfers
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    let Upload {
        fields: data,
        files,
        ..
    } = form(&app, req, &mut c, None).await?;
    let settings = if let Some(raw) = data["settings"].as_str() {
        let v = serde_json::from_str(raw).map_err(|_| Error::bad("Invalid settings."))?;
        shares::prepare(&app, v).await?
    } else {
        let name = data["name"]
            .as_str()
            .or_else(|| files.first().map(|f| f.name.as_str()))
            .unwrap_or("Files");
        let hours = data["hours"]
            .as_str()
            .unwrap_or("168")
            .parse::<i64>()
            .map_err(|_| Error::bad("Invalid expiry."))?;
        if !matches!(hours, 0 | 1 | 24 | 168 | 720) {
            return Err(Error::bad("Invalid expiry."));
        }
        json!({"name":name.chars().take(100).collect::<String>(),"allow_upload":false,"expires_hours":(hours>0).then_some(hours)})
    };
    let length = app.cfg.code_length;
    let limit = app.cfg.max_text;
    save(&app, files, move |db, files| {
        let user = c.active_owner(db)?;
        let mut s = if let Some(id) = data["id"].as_str() {
            let s = Share::owned(
                db,
                id.parse().map_err(|_| Error::bad("Invalid share."))?,
                user,
            )?;
            if s.upload || s.code != data["code"] || s.state() != "active" {
                return Err(Error::bad("Open this share to continue."));
            }
            s
        } else {
            let s = Share::create(db, user, &settings, length)?;
            log(
                db,
                user,
                "share_created",
                s.title(),
                Some(&s.code),
                c.actor(),
            )?;
            s
        };
        insert(db, &mut s, &data, files, limit, &c, false)?;
        Ok(Json(json!({"success":true,"session":s.info(&c.base)})).into_response())
    })
    .await
}
