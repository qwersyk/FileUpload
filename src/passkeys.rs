use crate::{
    App, Error, Result,
    auth::{self, Client, digest, set_cookie},
    db::{log, now},
};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use passkey_auth::{
    Attachment, AuthenticationResponse, AuthenticationState, CosePublicKey, CredentialId,
    PasskeyCredential, RegistrationResponse, RegistrationState, Webauthn,
};
use rand::{RngCore, rngs::OsRng};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use time::SignedDuration as Duration;
use url::Url;

fn invalid() -> Error {
    Error::bad("Could not verify this passkey. Try signing in again.")
}

pub async fn handle(
    State(app): State<App>,
    Extension(c): Extension<Client>,
    Path((name, action)): Path<(String, String)>,
    headers: HeaderMap,
    Json(data): Json<Value>,
) -> Result<Response> {
    let origin = c
        .passkeys
        .clone()
        .filter(|s| Some(s.as_str()) == auth::get(&headers, "origin"))
        .ok_or_else(Error::forbidden)?;
    let rp = Url::parse(&origin)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .ok_or_else(invalid)?;
    let wa = Webauthn::new(&rp, "FileUpload", &origin)
        .require_user_verification(true)
        .require_user_handle(true)
        .authenticator_attachment(Attachment::Any)
        .allow_es384(true)
        .allow_es512(true)
        .allow_rs384(true)
        .allow_rs512(true)
        .allow_rsa_pss(true);
    let secure = c.secure;
    if name != "login" {
        c.owner()?;
    }
    match (name.as_str(), action.as_str()) {
        ("register" | "login", "options") => {
            let (options, state, label, account) = if name == "register" {
                app.check_password(&c, data["password"].as_str().unwrap_or_default().into())
                    .await?;
                let label = data["label"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.chars().count() <= 60)
                    .ok_or_else(|| Error::bad("Give the passkey a name (up to 60 characters)."))?
                    .to_owned();
                let user = c.owner()?;
                let keys = app
                    .db
                    .run(move |db| {
                        let mut q = db.prepare(
                            "SELECT credential_id,handle FROM passkey WHERE user_id=? AND rp_id=?",
                        )?;
                        Ok(q.query_map(params![user, rp], |r| {
                            Ok((CredentialId(r.get(0)?), r.get::<_, Vec<u8>>(1)?))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?)
                    })
                    .await?;
                if keys.len() >= 20 {
                    return Err(Error::bad("Remove an unused passkey first."));
                }
                let mut handle = vec![0; 32];
                if let Some((_, stored)) = keys.first() {
                    handle = stored.clone()
                } else {
                    OsRng.fill_bytes(&mut handle)
                }
                let ids: Vec<_> = keys.into_iter().map(|(id, _)| id).collect();
                let (opts, state) =
                    wa.start_registration(&handle, c.username(), c.username(), &ids);
                let mut options = json!(opts);
                options["authenticatorSelection"]["residentKey"] = json!("required");
                options["authenticatorSelection"]["requireResidentKey"] = json!(true);
                (options, json!(state), Some(label), c.session)
            } else {
                app.db.throttle(format!("passkey:{}", c.ip), 30, 60).await?;
                let (opts, state) = wa.start_authentication_with_creds(&[]);
                (json!(opts), json!(state), None, None)
            };
            let raw = auth::token();
            let key = digest(&raw);
            app.db
                .run(move |db| {
                    db.execute(
                        "INSERT INTO key_challenge(token,expires_at,origin,challenge,account,label)
                    VALUES(?,?,?,?,?,?)",
                        params![
                            key,
                            now() + Duration::minutes(2),
                            origin,
                            state.to_string().as_bytes(),
                            account,
                            label
                        ],
                    )?;
                    Ok(())
                })
                .await?;
            let mut res = Json(json!({"options":options})).into_response();
            set_cookie(&mut res, "fu_key", &raw, secure);
            Ok(res)
        }
        ("register" | "login", "finish") => {
            let token = auth::cookie(&headers, "fu_key").ok_or_else(invalid)?;
            let account = if name == "register" {
                c.session.clone()
            } else {
                None
            };
            let (raw, label) = app
                .db
                .run(move |db| {
                    db.query_row(
                        "DELETE FROM key_challenge WHERE token=? AND origin=?
                    AND account IS ? AND expires_at>? RETURNING challenge,label",
                        params![token, origin, account, now()],
                        |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Option<String>>(1)?)),
                    )
                    .optional()?
                    .ok_or_else(invalid)
                })
                .await?;
            let cred = &data["credential"];
            if cred["type"] != "public-key" || cred["id"] != cred["rawId"] {
                return Err(invalid());
            }
            let mut body = cred["response"].clone();
            body.as_object_mut()
                .ok_or_else(invalid)?
                .insert("id".into(), cred["id"].clone());
            let mut res = if name == "register" {
                let state: RegistrationState =
                    serde_json::from_slice(&raw).map_err(|_| invalid())?;
                let resp: RegistrationResponse =
                    serde_json::from_value(body).map_err(|_| invalid())?;
                let handle = state.user_id.clone();
                let key = auth::blocking(app.crypto.clone(), move || {
                    wa.finish_registration(&state, &resp).map_err(|_| invalid())
                })
                .await?;
                let name = label.ok_or_else(invalid)?;
                let id = app
                    .db
                    .write(move |db| {
                        let user = c.active_owner(db)?;
                        let affected = db.execute(
                            "INSERT OR IGNORE INTO passkey(user_id,rp_id,label,credential_hash,credential_id,
                        public_key,handle,counter,created_at,backup_eligible,backup_state) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
                            params![
                                user,
                                rp,
                                name,
                                digest(key.id.as_bytes()),
                                key.id.as_bytes(),
                                key.public_key_cose.as_bytes(),
                                handle,
                                key.counter,
                                now(),
                                key.backup_eligible,
                                key.backup_state
                            ],
                        )?;
                        if affected == 0 {
                            return Err(Error::bad("This passkey is already registered."));
                        }
                        let id = db.last_insert_rowid();
                        log(db, user, "passkey_added", &name, None, c.actor())?;
                        Ok(id)
                    })
                    .await?;
                Json(json!({"success":true,"id":id})).into_response()
            } else {
                let state: AuthenticationState =
                    serde_json::from_slice(&raw).map_err(|_| invalid())?;
                let resp: AuthenticationResponse =
                    serde_json::from_value(body).map_err(|_| invalid())?;
                let id = CredentialId::from_b64url(&resp.id).map_err(|_| invalid())?;
                let hash = digest(id.as_bytes());
                let handle = URL_SAFE_NO_PAD
                    .decode(resp.user_handle.as_deref().ok_or_else(invalid)?)
                    .map_err(|_| invalid())?;
                let (row, user, key, label, username) = app
                    .db
                    .run(move |db| {
                        db.query_row(
                            "SELECT p.id,p.user_id,p.public_key,p.counter,p.backup_eligible,p.backup_state,p.label,u.username
                        FROM passkey p JOIN user u ON u.id=p.user_id WHERE credential_hash=? AND rp_id=? AND handle=?",
                            params![hash, rp, handle],
                            |r| {
                                let mut key =
                                    PasskeyCredential::new(id, CosePublicKey(r.get(2)?), r.get(3)?);
                                key.backup_eligible = r.get(4)?;
                                key.backup_state = r.get(5)?;
                                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, key, r.get::<_,String>(6)?, r.get::<_,String>(7)?))
                            },
                        )
                        .optional()?
                        .ok_or_else(invalid)
                    })
                    .await?;
                let counter = key.counter;
                let id = key.id.0.clone();
                let success = auth::blocking(app.crypto.clone(), move || {
                    wa.finish_authentication(&state, &resp, &key)
                        .map_err(|_| invalid())
                })
                .await?;
                let raw = app
                    .db
                    .write(move |db| {
                        if db.execute(
                            "UPDATE passkey SET counter=?,last_used_at=?,backup_eligible=?,backup_state=?
                        WHERE id=? AND user_id=? AND credential_id=? AND counter=?",
                            params![success.new_counter, now(), success.backup_eligible, success.backup_state, row, user, id, counter],
                        )? != 1
                        {
                            return Err(invalid());
                        }
                        log(db, user, "passkey_login", &label, None, (&username, c.ip))?;
                        auth::session(db, c.session.as_deref(), Some(user))
                    })
                    .await?;
                let next = auth::safe_next(data["next"].as_str().unwrap_or("/admin"));
                let mut res = Json(json!({"success":true,"next":next})).into_response();
                set_cookie(&mut res, "fu", &raw, secure);
                res
            };
            set_cookie(&mut res, "fu_key", "", secure);
            Ok(res)
        }
        (key, "remove") => {
            let id = key.parse::<i64>().map_err(|_| invalid())?;
            app.check_password(&c, data["password"].as_str().unwrap_or_default().into())
                .await?;
            app.db
                .write(move |db| {
                    let user = c.active_owner(db)?;
                    let label: String = db.query_row(
                        "DELETE FROM passkey WHERE id=? AND user_id=? RETURNING label",
                        params![id, user],
                        |row| row.get(0),
                    )?;
                    log(db, user, "passkey_removed", &label, None, c.actor())
                })
                .await?;
            Ok(Json(json!({"success":true})).into_response())
        }
        _ => Err(Error::missing()),
    }
}
