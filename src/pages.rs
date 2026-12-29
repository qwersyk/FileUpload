use crate::{
    App, Error, Result,
    auth::{self, Client, Owner, redirect, safe_next},
    db::{Time, iso},
    items,
    shares::{Access, Share, existing_code},
    ui::render,
};
use axum::{
    Extension, Json,
    extract::{OriginalUri, Path, Query, State},
    http::{HeaderMap, StatusCode as Status},
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn access(
    c: &Client,
    signing_in: bool,
    next: &str,
    value: &str,
    error: Option<(Status, &str)>,
) -> Result<Response> {
    let (status, message) = error.unwrap_or((Status::OK, ""));
    let login_url = if next.is_empty() || next == "/admin" {
        "/login".into()
    } else {
        format!(
            "/login?{}",
            serde_urlencoded::to_string([("next", next)]).map_err(Error::internal)?
        )
    };
    let mut res = render(
        "access.html",
        json!({
            "current_user": {"is_authenticated": c.user.is_some()},
            "passkeys_enabled": c.passkeys.is_some(),
            "signing_in": signing_in, "next_url":next, "login_url":login_url,
            "error": if signing_in { message } else { "" },
            "code_error": if signing_in { "" } else { message },
            "code_value": if signing_in { String::new() } else { value.chars().take(2048).collect() },
            "username": if signing_in { value } else { "" },
        }),
    )?;
    *res.status_mut() = status;
    Ok(res)
}

pub async fn home(Extension(c): Extension<Client>) -> Result<Response> {
    access(&c, false, "", "", None)
}

pub async fn login(
    Extension(c): Extension<Client>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response> {
    let next = safe_next(q.get("next").map_or("", String::as_str));
    if c.user.is_some() {
        return Ok(redirect(next));
    }
    access(&c, true, next, "", None)
}

pub async fn go(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Query(q): Query<HashMap<String, String>>,
    h: HeaderMap,
) -> Result<Response> {
    let raw = q.get("code").map_or("", |s| s.trim());
    let code = raw
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_owned();
    let json = auth::get(&h, "accept") == Some("application/json");
    let bad = if !existing_code(&code) {
        Some((Status::BAD_REQUEST, "Enter a share code or link."))
    } else {
        let key = code.clone();
        let found = app
            .db
            .run(move |db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM upload_session WHERE short_code=?)",
                    [key],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .await?;
        (!found).then_some((Status::NOT_FOUND, "No share found. Check the code or link."))
    };
    if let Some((status, msg)) = bad {
        if json {
            return Err(Error::new(status, msg));
        }
        return access(&c, false, "", raw, Some((status, msg)));
    }
    let url = format!("/{code}");
    Ok(if json {
        Json(json!({"url":url})).into_response()
    } else {
        redirect(&url)
    })
}

pub async fn missing() -> Result<Response> {
    let mut res = render(
        "error.html",
        json!({
            "code":404, "title":"Share not found",
            "message":"Check your link or ask the sender for a new one."
        }),
    )?;
    *res.status_mut() = Status::NOT_FOUND;
    Ok(res)
}

fn keys(db: &Connection, user: i64) -> Result<Vec<Value>> {
    let mut stmt = db.prepare("SELECT id,label,rp_id,created_at,last_used_at FROM passkey WHERE user_id=? ORDER BY id DESC")?;
    Ok(stmt
        .query_map([user], |r| {
            Ok(
                json!({"id":r.get::<_,i64>(0)?,"label":r.get::<_,String>(1)?,
                 "rp_id":r.get::<_,String>(2)?,"created_at":iso(r.get(3)?),
                 "last_used_at":r.get::<_,Option<Time>>(4)?.map(iso)}),
            )
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn tokens(db: &Connection, user: i64) -> Result<Vec<Value>> {
    let mut stmt = db.prepare(
        "SELECT t.id,t.kind,coalesce(t.name,c.client_name,'Unnamed app'),t.scope,t.expires_at,t.last_used_at,t.created_at
         FROM api_token t LEFT JOIN o_auth_client c ON c.client_id=t.client_id
         WHERE t.user_id=? AND (t.kind='personal' OR coalesce(t.refresh_expires_at,t.expires_at)>?)
         ORDER BY t.id DESC")?;
    Ok(stmt
        .query_map(params![user, crate::db::now()], |r| {
            Ok(json!({"id":r.get::<_,i64>(0)?,"kind":r.get::<_,String>(1)?,
            "name":r.get::<_,String>(2)?,"scope":r.get::<_,String>(3)?,
            "expires_at":r.get::<_,Option<Time>>(4)?.map(iso),
            "last_used_at":r.get::<_,Option<Time>>(5)?.map(iso),
            "created_at":iso(r.get(6)?)}))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn account(db: &Connection, c: &Client, app: &App) -> Result<Value> {
    let Some(u) = c.user.as_ref() else {
        return Ok(Value::Null);
    };
    let prefs = db
        .query_row(
            "SELECT mode,hours FROM preferences WHERE user_id=?",
            [u.id],
            |r| Ok(json!({"mode":r.get::<_,String>(0)?,"hours":r.get::<_,i64>(1)?})),
        )
        .optional()?
        .unwrap_or_else(|| json!({"mode":"send","hours":168}));
    Ok(
        json!({"id":u.id,"name":u.name,"prefs":prefs,"passkeys":c.passkeys.is_some(),"mcp":app.cfg.mcp,"base":c.base}),
    )
}

fn activity(db: &Connection, user: i64) -> Result<Vec<Value>> {
    let mut query = db.prepare_cached(
        "SELECT kind,detail,share_code,actor,created_at,ip FROM event
         WHERE user_id=? ORDER BY id DESC LIMIT 300",
    )?;
    Ok(query
        .query_map([user], |r| {
            Ok(json!({
                "kind":r.get::<_,String>(0)?,
                "detail":r.get::<_,Option<String>>(1)?,
                "share_code":r.get::<_,Option<String>>(2)?,
                "actor":r.get::<_,Option<String>>(3)?,
                "created_at":iso(r.get(4)?),
                "ip":r.get::<_,Option<String>>(5)?
            }))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

// Both the initial page and in-app navigation read the same model.
fn workspace_data(db: &Connection, app: &App, c: &Client, panel: &str) -> Result<Value> {
    let user = c.owner()?;
    let mut data = json!({
        "user":account(db,c,app)?,
        "max_upload":app.cfg.max_upload,
        "max_text":app.cfg.max_text
    });
    match panel {
        "shares" | "files" => {
            let shares = Share::list(db, user)?;
            if panel == "files" {
                let items = items::library(db, user)?;
                let bytes: i64 = shares.iter().map(|s| s.bytes).sum();
                data["summary"] = json!({"items":items.len(),"bytes":bytes});
                data["uploads"] = Value::Array(items);
            }
            data["shares"] = Value::Array(shares.iter().map(|s| s.info(&c.base)).collect());
        }
        "activity" => data["events"] = Value::Array(activity(db, user)?),
        "settings" => {
            data["settings"] = json!({"keys":keys(db,user)?, "storage":Share::stats(db,user)?});
        }
        "connect" => {
            let (apps, personal) = tokens(db, user)?
                .into_iter()
                .partition(|t| t["kind"] == "oauth");
            data["apps"] = Value::Array(apps);
            data["personal"] = Value::Array(personal);
            data["mcp_url"] = json!(format!("{}/mcp", c.base));
            data["secure_origin"] = json!(c.base.starts_with("https://"));
        }
        _ => return Err(Error::missing()),
    }
    Ok(data)
}

fn panel_request(h: &HeaderMap) -> bool {
    auth::get(h, "x-fileupload-panel") == Some("1")
}

pub async fn admin(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Response> {
    let path = uri.path();
    if c.user.is_none() {
        return Ok(redirect(&format!("/login?next={path}")));
    }
    let panel = match path {
        "/admin" => "shares",
        "/admin/files" => "files",
        "/admin/activity" => "activity",
        "/admin/settings" => "settings",
        "/admin/connect" => "connect",
        _ => return missing().await,
    };
    let db = app.db.clone();
    let mut data = db
        .run(move |db| workspace_data(db, &app, &c, panel))
        .await?;
    data["screen"] = json!(if panel == "shares" {
        "dashboard"
    } else {
        panel
    });
    data["panel_request"] = json!(panel_request(&headers));
    render(&format!("admin/{panel}.html"), data)
}

pub async fn workspace(
    State(app): State<App>,
    Owner(c): Owner,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Value>> {
    let db = app.db.clone();
    db.run(move |db| {
        Ok(Json(workspace_data(
            db,
            &app,
            &c,
            q.get("view").map_or("shares", String::as_str),
        )?))
    })
    .await
}

pub async fn share(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    if !existing_code(&code) {
        return missing().await;
    }
    let db = app.db.clone();
    let redirect_url = format!("/login?next=/{code}");
    let result = db
        .run(move |db| {
            let access = Access::load(db, &c, &code)?;
            if access.needs_login && c.user.is_none() {
                return Ok(None);
            }
            let mut data = json!({"screen":"upload_page","panel_request":panel_request(&headers)});
            if access.owner {
                data["user"] = account(db, &c, &app)?;
            }
            data["payload"] = access.payload(db, &c.base)?;
            Ok(Some(data))
        })
        .await;
    match result {
        Ok(Some(data)) => render("share.html", data),
        Ok(None) => Ok(redirect(&redirect_url)),
        Err(err) if matches!(err.status, Status::NOT_FOUND | Status::FORBIDDEN) => missing().await,
        Err(err) => Err(err),
    }
}

pub async fn search(
    State(app): State<App>,
    Owner(c): Owner,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Value>> {
    let term = q.get("q").map_or(String::new(), |s| {
        s.trim()
            .chars()
            .take(150)
            .collect::<String>()
            .to_lowercase()
    });
    app.db
        .run(move |db| {
            let user = c.owner()?;
            // Match Unicode names directly. Never read notes, file bodies or PINs for the launcher.
            let mut found = Vec::new();
            let mut matching_shares = std::collections::HashSet::new();
            let mut shares = db.prepare_cached(
                "SELECT short_code,coalesce(custom_name,short_code) FROM upload_session
                 WHERE user_id=? ORDER BY id DESC",
            )?;
            let mut rows = shares.query([user])?;
            while let Some(row) = rows.next()? {
                let code: String = row.get(0)?;
                let name: String = row.get(1)?;
                if term.is_empty() || name.to_lowercase().contains(&term) || code.to_lowercase().contains(&term) {
                    if found.len() < 6 {
                        found.push(json!({"code":code,"name":name}));
                    }
                    if term.is_empty() && found.len() == 6 { break; }
                    matching_shares.insert(code);
                }
            }
            let mut files = db.prepare_cached(
                "SELECT u.id,coalesce(u.original_filename,CASE u.upload_type WHEN 'text' THEN 'Note' ELSE 'Link' END),s.short_code
                 FROM upload u JOIN upload_session s ON s.id=u.session_id
                 WHERE s.user_id=? AND (u.expires_at IS NULL OR u.expires_at>?) ORDER BY u.id DESC",
            )?;
            let mut rows = files.query(params![user,crate::db::now()])?;
            let limit = found.len() + 12;
            while let Some(row) = rows.next()? {
                let name: String = row.get(1)?;
                let code: String = row.get(2)?;
                if term.is_empty() || matching_shares.contains(&code) || name.to_lowercase().contains(&term) {
                    found.push(json!({"id":row.get::<_,i64>(0)?,"name":name,"code":code}));
                    if found.len() == limit { break; }
                }
            }
            Ok(Json(json!({"results":found})))
        })
        .await
}

#[derive(Deserialize)]
pub struct Preferences {
    mode: String,
    hours: i64,
}
pub async fn preferences(
    State(app): State<App>,
    Owner(c): Owner,
    Json(form): Json<Preferences>,
) -> Result<Json<Value>> {
    if !matches!(form.mode.as_str(), "send" | "collect" | "exchange")
        || !matches!(form.hours, 0 | 1 | 24 | 168 | 720)
    {
        return Err(Error::bad("Choose an access mode and expiry."));
    }
    app.db
        .run(move |db| {
            db.execute(
                "INSERT INTO preferences(user_id,mode,hours) VALUES(?,?,?)
                 ON CONFLICT(user_id) DO UPDATE SET mode=excluded.mode,hours=excluded.hours",
                params![c.active_owner(db)?, form.mode, form.hours],
            )?;
            Ok(Json(json!({"success":true})))
        })
        .await
}

pub async fn purge(State(app): State<App>, Owner(c): Owner) -> Result<Json<Value>> {
    let removed = app
        .db
        .write(move |db| crate::db::purge_items(db, Some(c.active_owner(db)?)))
        .await?;
    app.remove_garbage().await?;
    Ok(Json(json!({"success":true,"removed":removed})))
}
