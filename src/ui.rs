use crate::{Error, Result, auth};
use axum::{
    extract::Path,
    http::{HeaderMap, StatusCode as Status, header::*},
    response::{Html, IntoResponse, Response},
};
use minijinja::{Environment, Value};
use serde::Serialize;
use std::{collections::HashMap, sync::LazyLock};

// Only files listed here are served. There is no filesystem access at request time.
struct Asset {
    bytes: &'static [u8],
    mime: &'static str,
    tag: String,
}

static ASSETS: LazyLock<HashMap<&str, Asset>> = LazyLock::new(|| {
    macro_rules! assets {
        ($($name:literal),+ $(,)?) => {{
            [$({
                let bytes = &include_bytes!(concat!("../static/", $name))[..];
                ($name, Asset {
                    bytes,
                    mime: mime_guess::from_path($name).first_raw().unwrap_or("application/octet-stream"),
                    tag: auth::digest(bytes),
                })
            }),+].into_iter().collect()
        }}
    }
    assets!(
        "css/app.css",
        "css/flow.css",
        "chevron.svg",
        "favicon.svg",
        "js/account.js",
        "js/admin.js",
        "js/core.js",
        "js/draft.js",
        "js/files.js",
        "js/home.js",
        "js/motion.js",
        "js/passkeys.js",
        "js/share-form.js",
        "js/share.js",
        "js/transfer.js",
        "js/viewer.js",
        "js/workspace.js",
    )
});

pub async fn asset(Path(name): Path<String>, headers: HeaderMap) -> Result<Response> {
    let a = ASSETS.get(name.as_str()).ok_or_else(Error::missing)?;
    let tag = format!("W/\"{}\"", a.tag);
    let unchanged = auth::get(&headers, "if-none-match")
        .is_some_and(|tags| tags.split(',').any(|v| v.trim() == tag || v.trim() == "*"));
    let mut res = if unchanged {
        Status::NOT_MODIFIED.into_response()
    } else {
        ([(CONTENT_TYPE, a.mime)], a.bytes).into_response()
    };
    let h = res.headers_mut();
    h.insert(CACHE_CONTROL, HeaderValue::from_static("public, no-cache"));
    h.insert(ETAG, tag.parse().map_err(Error::internal)?);
    h.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    Ok(res)
}

pub async fn favicon(headers: HeaderMap) -> Result<Response> {
    asset(Path("favicon.svg".into()), headers).await
}

fn filesize(bytes: u64) -> String {
    let mut size = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        if size < 1024.0 {
            break;
        }
        size /= 1024.0;
        unit = next;
    }
    if unit == "B" || size >= 100.0 {
        format!("{size:.0} {unit}")
    } else {
        format!("{size:.1} {unit}")
    }
}

fn icon(name: &str, class: Option<&str>) -> Value {
    let class = class.unwrap_or_default();
    if !name
        .bytes()
        .chain(class.bytes())
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Value::UNDEFINED;
    }
    let classes = if class.is_empty() {
        "icon".to_string()
    } else {
        format!("icon {class}")
    };
    Value::from_safe_string(format!(
        r##"<svg class="{classes}" aria-hidden="true" focusable="false"><use href="#icon-{name}"></use></svg>"##
    ))
}

static TEMPLATES: LazyLock<Environment<'static>> = LazyLock::new(|| {
    let mut env = Environment::new();
    env.add_filter("filesize", filesize);
    env.add_function("icon", icon);
    env.add_function("static_url", |name: &str| {
        // Only embed paths from the compiled asset list.
        let Some((path, asset)) = ASSETS.get_key_value(name) else {
            return Err(minijinja::Error::new(
                minijinja::ErrorKind::InvalidOperation,
                "unknown asset",
            ));
        };
        Ok(Value::from_safe_string(format!(
            "/static/{path}?v={}",
            &asset.tag[..12]
        )))
    });
    macro_rules! templates {
        ($($name:literal),+ $(,)?) => {
            $(env.add_template($name, include_str!(concat!("../templates/", $name)))
                .expect(concat!("invalid template ", $name));)+
        }
    }
    templates!(
        "base.html",
        "error.html",
        "access.html",
        "share.html",
        "oauth_consent.html",
        "_icons.svg",
        "_share_dialog.html",
        "_viewer.html",
        "admin/_layout.html",
        "admin/_library.html",
        "admin/_macros.html",
        "admin/shares.html",
        "admin/files.html",
        "admin/connect.html",
        "admin/settings.html",
        "admin/activity.html",
    );
    env
});

pub fn render(name: &str, data: impl Serialize) -> Result<Response> {
    let body = TEMPLATES
        .get_template(name)
        .and_then(|t| t.render(data))
        .map_err(Error::internal)?;
    Ok(Html(body).into_response())
}
