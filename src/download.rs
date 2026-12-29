use crate::{
    App, Error, Result,
    auth::{self, Client},
    items::{self, Item},
    shares::Access,
    storage,
};
use axum::{
    Extension,
    body::{Body, Bytes},
    extract::{OriginalUri, Path, State},
    http::{HeaderMap, Method, StatusCode, header::*},
    response::{IntoResponse, Response},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufWriter, Seek, Write},
    path::PathBuf,
};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
    sync::mpsc,
};
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::io::ReaderStream;
use zip::{ZipWriter, write::SimpleFileOptions};

const SANDBOX: &str = "sandbox allow-scripts allow-downloads; frame-ancestors 'self'; base-uri 'none'; form-action 'none'";

fn disposition(name: &str, attachment: bool) -> String {
    let safe = items::filename(name);
    let fallback: String = safe
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    let mode = if attachment { "attachment" } else { "inline" };
    format!(
        "{mode}; filename=\"{fallback}\"; filename*=UTF-8''{}",
        utf8_percent_encode(&safe, NON_ALPHANUMERIC)
    )
}

#[derive(Clone)]
pub struct StoredContent;

fn protect(mut res: Response, access: &Access) -> Response {
    res.extensions_mut().insert(StoredContent);
    let headers = res.headers_mut();
    // PDF plug-ins do not run inside a CSP sandbox. HTML and SVG always do.
    let policy = if headers
        .get(CONTENT_TYPE)
        .is_some_and(|t| t == "application/pdf")
    {
        "default-src 'none'; frame-ancestors 'self'; base-uri 'none'; form-action 'none'"
    } else {
        SANDBOX
    };
    headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    let s = &access.share;
    if s.pin.is_none()
        && !s.private
        && s.download
        && s.state() == "active"
        && !s.max_downloads.is_some_and(|_| access.owner)
    {
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
        headers.insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, HEAD, OPTIONS"),
        );
        headers.insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Range, If-None-Match, If-Modified-Since"),
        );
        headers.insert(
            "cross-origin-resource-policy",
            HeaderValue::from_static("cross-origin"),
        );
        headers.insert(
            ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(
                "Content-Disposition, Content-Length, Content-Range, Accept-Ranges",
            ),
        );
    } else {
        headers.insert(
            "cross-origin-resource-policy",
            HeaderValue::from_static("same-origin"),
        );
    }
    res
}

pub async fn preflight(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Path(params): Path<HashMap<String, String>>,
) -> Result<Response> {
    let code = params.get("code").ok_or_else(Error::missing)?.clone();
    let a = app.db.run(move |db| Access::load(db, &c, &code)).await?;
    Ok(protect(StatusCode::NO_CONTENT.into_response(), &a))
}

fn charge(db: &Connection, a: &Access, ids: &[i64]) -> Result<()> {
    if a.owner {
        return Ok(());
    }
    let s = &a.share;
    let n = ids.len() as i64;
    if db.execute(
        "UPDATE upload_session SET download_count=download_count+?1 WHERE id=?2 AND
        (max_downloads IS NULL OR download_count+?1<=max_downloads)",
        params![n, s.id],
    )? != 1
    {
        return Err(Error::bad("This would exceed the download limit."));
    }
    let mut counter =
        db.prepare_cached("UPDATE upload SET download_count=download_count+1 WHERE id=?")?;
    for id in ids {
        counter.execute([id])?;
    }
    Ok(())
}

fn range(header: &str, len: u64) -> Option<(u64, u64)> {
    if len == 0 {
        return None;
    }
    let (a, b) = header.strip_prefix("bytes=")?.split_once('-')?;
    if a.is_empty() {
        let n = b.parse::<u64>().ok()?;
        return (n > 0).then_some((len.saturating_sub(n), len - 1));
    }
    let start = a.parse::<u64>().ok()?;
    let end = if b.is_empty() {
        len - 1
    } else {
        b.parse::<u64>().ok()?.min(len - 1)
    };
    (start <= end).then_some((start, end))
}

async fn serve(
    app: &App,
    c: Client,
    code: String,
    op: &str,
    target: Target,
    method: Method,
    headers: HeaderMap,
) -> Result<Response> {
    let download = op == "download";
    let lookup = code.clone();
    let client = c.clone();
    let (a, item) = app
        .db
        .run(move |db| {
            let a = Access::load(db, &client, &lookup)?;
            let by_path = matches!(target, Target::Name(_));
            if a.needs_login && client.user.is_none() && by_path {
                return Err(Error::login());
            }
            a.check(false)?;
            if a.limited() && !download {
                return Err(Error::new(StatusCode::FORBIDDEN, "Download this item to view it."));
            }
            let item = match target {
                Target::Id(id) => Item::get(db, id)?,
                Target::Name(name) => {
                    let clean = items::clean_path(&name);
                    if clean.is_empty() {
                        return Err(Error::missing());
                    }
                    // Resolve the exact path first, then the root file, then a
                    // legacy filename. Check the chosen file's expiry below.
                    db.query_row(
                        "SELECT * FROM upload WHERE session_id=?1 AND upload_type='file'
                         AND (content=?2 OR original_filename=?2)
                         ORDER BY CASE WHEN content=?2 THEN 0 WHEN content IS NULL THEN 1 ELSE 2 END,
                                  trusted DESC,id DESC LIMIT 1",
                        params![a.share.id, clean],
                        Item::row,
                    )?
                }
            };
            if item.share != a.share.id {
                return Err(Error::missing());
            }
            if !item.live() {
                return Err(if by_path { Error::missing() } else { Error::closed() });
            }
            Ok((a, item))
        })
        .await?;
    if op == "open" {
        if item.kind() != "html" {
            return Err(Error::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "Choose an HTML file.",
            ));
        }
        return Ok(protect(auth::redirect(&item.file_url(&code)), &a));
    }
    let trusted_page = op == "files" && item.may_run(&a.share);
    let (mut res, name, media, account) = match item.ty.as_str() {
        "file" if matches!(op, "preview" | "thumb" | "download" | "files") => {
            let thumb = op == "thumb";
            let path = if thumb && item.kind() == "image" {
                storage::thumbnail(app, &item).await?
            } else if thumb {
                return Err(Error::missing());
            } else {
                storage::path(
                    &app.cfg.uploads,
                    item.disk.as_deref().ok_or_else(Error::missing)?,
                )
                .ok_or_else(Error::missing)?
            };
            let mut file = File::open(path).await?;
            let len = file.metadata().await?.len();
            let mime = if thumb {
                "image/webp"
            } else if matches!(item.kind(), "text" | "code") && !matches!(op, "files" | "download")
            {
                "text/plain; charset=utf-8"
            } else {
                mime_guess::from_path(&item.name)
                    .first_raw()
                    .unwrap_or("application/octet-stream")
            };
            let (start, size, partial) = if let Some(header) = auth::get(&headers, "range") {
                let Some((a, b)) = range(header, len) else {
                    return Ok((
                        StatusCode::RANGE_NOT_SATISFIABLE,
                        [(CONTENT_RANGE, format!("bytes */{len}"))],
                    )
                        .into_response());
                };
                file.seek(io::SeekFrom::Start(a)).await?;
                (a, b - a + 1, Some(format!("bytes {a}-{b}/{len}")))
            } else {
                (0, len, None)
            };
            let body = if method == Method::HEAD {
                Body::empty()
            } else {
                Body::from_stream(ReaderStream::with_capacity(file.take(size), 128 * 1024))
            };
            let mut res = Response::new(body);
            res.headers_mut().insert(CONTENT_LENGTH, size.into());
            res.headers_mut()
                .insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
            if let Some(range) = partial {
                *res.status_mut() = StatusCode::PARTIAL_CONTENT;
                res.headers_mut()
                    .insert(CONTENT_RANGE, range.parse().map_err(Error::internal)?);
            }
            (
                res,
                item.name.clone(),
                mime,
                download && (start == 0 || a.share.max_downloads.is_some()),
            )
        }
        "text" if download || op == "view" => (
            item.content.clone().into_response(),
            format!("{}.txt", item.name),
            "text/plain; charset=utf-8",
            download,
        ),
        "url" if download && items::safe_url(&item.content) => (
            format!("[InternetShortcut]\r\nURL={}\r\n", item.content).into_response(),
            format!("{}.url", item.name),
            "text/plain; charset=utf-8",
            true,
        ),
        _ => return Err(Error::missing()),
    };
    if account && method == Method::GET && !a.owner {
        app.db
            .write(move |db| {
                let current = Access::load(db, &c, &code)?;
                current.check(false)?;
                let fresh = Item::get(db, item.id)?;
                if fresh.share != current.share.id || fresh.created != item.created || !fresh.live()
                {
                    return Err(Error::missing());
                }
                charge(db, &current, &[item.id])
            })
            .await?;
    }
    res.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(media));
    res.headers_mut().insert(
        CONTENT_DISPOSITION,
        disposition(&name, download)
            .parse()
            .map_err(Error::internal)?,
    );
    let mut res = protect(res, &a);
    // Only the canonical URL of an owner-approved HTML page can use this origin.
    // Previews, visitor uploads and attachments always keep their sandbox.
    if trusted_page {
        res.headers_mut().remove(CONTENT_SECURITY_POLICY);
    }
    Ok(res)
}

enum Target {
    Id(i64),
    Name(String),
}

pub async fn file(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Path((code, op, id)): Path<(String, String, i64)>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response> {
    serve(&app, c, code, &op, Target::Id(id), method, headers).await
}
#[derive(serde::Deserialize)]
pub struct RelativePath {
    code: String,
    #[serde(default)]
    name: String,
}

pub async fn relative(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Path(RelativePath { code, name }): Path<RelativePath>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
) -> Result<Response> {
    match serve(&app, c, code, "files", Target::Name(name), method, headers).await {
        Err(e) if e.status == StatusCode::UNAUTHORIZED => {
            let next = uri.path_and_query().map_or(uri.path(), |p| p.as_str());
            let query = serde_urlencoded::to_string([("next", next)]).map_err(Error::internal)?;
            Ok(auth::redirect(&format!("/login?{query}")))
        }
        other => other,
    }
}
pub async fn qr(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Path(code): Path<String>,
) -> Result<Response> {
    let url = app
        .db
        .run(move |db| {
            let a = Access::load(db, &c, &code)?;
            if a.needs_login {
                return Err(Error::forbidden());
            }
            Ok(a.share.url(&c.base))
        })
        .await?;
    let data = auth::blocking(app.previews, move || storage::qr(&url)).await?;
    Ok(([(CONTENT_TYPE, "image/png")], data).into_response())
}

// ZipWriter is synchronous. A bounded bridge keeps slow downloads from
// buffering whole files. Closing the HTTP body also stops the writer.
struct Pipe(mpsc::Sender<io::Result<Bytes>>);
impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .blocking_send(Ok(Bytes::copy_from_slice(buf)))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Entry {
    name: String,
    path: Option<PathBuf>,
    size: u64,
}
struct Archive {
    entries: Vec<Entry>,
    // Snapshot the notes in order. Spill large selections to a temporary file
    // so the writer doesn't need a database lock or a copy in RAM for every note.
    notes: tempfile::SpooledTempFile,
}
// Remember the next suffix for each path. Even thousands of identically
// named files only need one pass, including pre-existing "name (2)" files.
fn unique_path(names: &mut HashMap<String, usize>, original: String) -> String {
    let key = original.to_lowercase();
    let mut suffix = names.get(&key).copied().unwrap_or(1);
    if suffix == 1 {
        names.insert(key, 2);
        return original;
    }
    let (stem, extension) = original
        .rfind('.')
        .filter(|&i| !original[i..].contains('/'))
        .map_or((original.as_str(), ""), |i| original.split_at(i));
    loop {
        let candidate = format!("{stem} ({suffix}){extension}");
        suffix += 1;
        if let std::collections::hash_map::Entry::Vacant(slot) =
            names.entry(candidate.to_lowercase())
        {
            slot.insert(2);
            names.insert(key, suffix);
            return candidate;
        }
    }
}

fn archive(mut batch: Archive, out: Pipe) -> io::Result<()> {
    batch.notes.rewind()?;
    let mut buffer = BufWriter::with_capacity(128 * 1024, out);
    let mut zip = ZipWriter::new_stream(&mut buffer);
    let mut names = HashMap::new();
    for entry in batch.entries {
        let name = unique_path(&mut names, entry.name);
        let opts = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(entry.size >= u32::MAX as u64);
        zip.start_file(name, opts)?;
        if let Some(path) = entry.path {
            io::copy(&mut std::fs::File::open(path)?, &mut zip)?;
        } else {
            io::copy(&mut io::Read::take(&mut batch.notes, entry.size), &mut zip)?;
        }
    }
    zip.finish()?;
    buffer.flush()
}

pub async fn batch(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Path(code): Path<String>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let requested = if auth::get(&h, "content-type")
        .is_some_and(|s| s.starts_with("application/x-www-form-urlencoded"))
    {
        let form: Value =
            serde_urlencoded::from_bytes(&body).map_err(|_| Error::bad("Invalid selection."))?;
        let ids: Value = serde_json::from_str(form["ids"].as_str().unwrap_or(""))
            .map_err(|_| Error::bad("Invalid selection."))?;
        items::selection(&json!({"upload_ids":ids}))?
    } else {
        items::selection(
            &serde_json::from_slice(&body).map_err(|_| Error::bad("Invalid selection."))?,
        )?
    };
    let slot = app
        .archives
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    let root = app.cfg.uploads.clone();
    let (a, batch) = app
        .db
        .write(move |db| {
            let a = Access::load(db, &c, &code)?;
            a.check(false)?;
            let mut entries = Vec::with_capacity(requested.len());
            let mut notes = tempfile::spooled_tempfile(1024 * 1024);
            let mut ids = Vec::new();
            for id in requested {
                let u = Item::get(db, id)?;
                if u.share != a.share.id || !u.live() {
                    return Err(Error::missing());
                }
                let entry = if u.ty == "file" {
                    let path = storage::path(&root, u.disk.as_deref().ok_or_else(Error::missing)?)
                        .ok_or_else(Error::missing)?;
                    if !path.is_file() {
                        return Err(Error::missing());
                    }
                    Entry {
                        name: u.path(),
                        path: Some(path),
                        size: u.bytes as u64,
                    }
                } else {
                    notes.write_all(u.content.as_bytes())?;
                    Entry {
                        name: format!("{}.txt", items::filename(&u.name)),
                        path: None,
                        size: u.content.len() as u64,
                    }
                };
                ids.push(id);
                entries.push(entry);
            }
            charge(db, &a, &ids)?;
            Ok((a, Archive { entries, notes }))
        })
        .await?;
    let (tx, rx) = mpsc::channel(4);
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        if let Err(e) = archive(batch, Pipe(tx.clone())) {
            let _ = tx.blocking_send(Err(e));
        }
    });
    let filename = format!("{}.zip", a.share.title());
    let mut res = Response::new(Body::from_stream(ReceiverStream::new(rx)));
    res.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    res.headers_mut().insert(
        CONTENT_DISPOSITION,
        disposition(&filename, true)
            .parse()
            .map_err(Error::internal)?,
    );
    Ok(protect(res, &a))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zip_paths_handle_existing_suffixes_and_case_collisions() {
        let mut names = HashMap::new();
        for (original, path) in [
            ("docs/Note.txt", "docs/Note.txt"),
            ("docs/note (2).txt", "docs/note (2).txt"),
            ("docs/NOTE.txt", "docs/NOTE (3).txt"),
            ("docs/Note.txt", "docs/Note (4).txt"),
            ("other/Note.txt", "other/Note.txt"),
            ("v1.0/README", "v1.0/README"),
            ("v1.0/README", "v1.0/README (2)"),
        ] {
            assert_eq!(unique_path(&mut names, original.into()), path);
        }
    }
}
