use super::*;

#[tokio::test]
async fn login_cookie_origin_and_password_change() {
    let site = Site::new().await;
    site.get("/admin").send().await.expect(302);
    site.post("/admin/session/create")
        .json(json!({}))
        .await
        .expect(401);
    let second = site.login().await;
    assert_eq!(second.headers["location"], "/admin");
    let cookie = second.headers["set-cookie"].to_str().unwrap();
    assert!(
        cookie.contains("HttpOnly")
            && cookie.contains("SameSite=Lax")
            && !cookie.contains("Max-Age")
    );
    for origin in ["null", "https://not-the-app.example"] {
        site.post("/admin/session/create")
            .owner()
            .header("origin", origin)
            .json(json!({}))
            .await
            .expect(403);
    }
    site.post("/logout")
        .owner()
        .header("sec-fetch-site", "cross-site")
        .send()
        .await
        .expect(403);
    let token = site
        .post("/admin/tokens/create")
        .owner()
        .json(json!({"name":"test"}))
        .await
        .expect(200)
        .json();
    let changed = site
        .post("/admin/password")
        .owner()
        .json(json!({"current":PASSWORD,"new":"a different test password"}))
        .await
        .expect(200);
    site.get("/admin")
        .header("cookie", &changed.cookie())
        .send()
        .await
        .expect(200);
    site.get("/admin")
        .header("cookie", &second.cookie())
        .send()
        .await
        .expect(302);
    site.post("/mcp")
        .bearer(token["token"].as_str().unwrap())
        .json(json!({}))
        .await
        .expect(401);
    site.post("/login")
        .form(&[("username", "owner"), ("password", PASSWORD)])
        .await
        .expect(401);
}

#[tokio::test]
async fn code_lookup_pages_and_safe_rendering() {
    let site = Site::new().await;
    for code in ["admin", "mcp", "oauth", "a/b", "x", "a b", "a%2fb"] {
        site.post("/admin/session/create")
            .owner()
            .json(json!({"code":code}))
            .await
            .expect(400);
    }
    let share = site
        .create(json!({"code":"hello","name":"</script><img src=x>"}))
        .await;
    assert_eq!(share["code"], "hello");
    site.post("/admin/session/create")
        .owner()
        .json(json!({"code":"hello"}))
        .await
        .expect(400);
    let url = "/api/go?code=https%3A%2F%2Fexample.org%2Fhello%2F%3Ffoo%23bar";
    assert_eq!(
        site.get(url).send().await.expect(302).headers["location"],
        "/hello"
    );
    assert_eq!(
        site.get(url)
            .header("accept", "application/json")
            .send()
            .await
            .expect(200)
            .json()["url"],
        "/hello"
    );
    site.get("/api/go?code=missing").send().await.expect(404);
    for path in [
        "/",
        "/login",
        "/admin",
        "/admin/files",
        "/admin/settings",
        "/admin/activity",
        "/admin/connect",
        "/hello",
    ] {
        let call = site.get(path);
        let res = if path.starts_with("/admin") {
            call.owner()
        } else {
            call
        }
        .send()
        .await
        .expect(200);
        assert!(
            res.headers["cache-control"]
                .to_str()
                .unwrap()
                .contains("no-store")
        );
        assert!(!res.text().contains("</script><img src=x>"));
        assert_eq!(res.headers["x-frame-options"], "DENY");
        assert!(
            res.headers["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("script-src 'self'")
        );
    }
    for path in [
        "/static/css/app.css",
        "/static/js/workspace.js",
        "/static/favicon.svg",
        "/hello/qr",
    ] {
        assert!(site.get(path).send().await.expect(200).bytes.len() > 100);
    }
    let js = site.get("/static/js/workspace.js").send().await.expect(200);
    let tag = js.headers["etag"].to_str().unwrap();
    let cached = site
        .get("/static/js/workspace.js")
        .header("if-none-match", tag)
        .send()
        .await
        .expect(304);
    assert!(cached.bytes.is_empty());
    site.get("/static/css/app.css")
        .header("if-none-match", tag)
        .send()
        .await
        .expect(200);
    site.get("/static/unknown").send().await.expect(404);
}

#[tokio::test]
async fn sign_in_and_logout_invalidate_old_pin_grants_and_cookies() {
    let site = Site::new().await;
    site.create(json!({"code":"safe","pin_code":"4371"})).await;
    let guest = site
        .post("/safe/verify-pin")
        .json(json!({"pin":"4371"}))
        .await
        .expect(200)
        .cookie();
    let signed_in = site
        .post("/login")
        .header("cookie", &guest)
        .form(&[("username", "owner"), ("password", PASSWORD)])
        .await
        .expect(302);
    let cookie = signed_in.headers["set-cookie"].to_str().unwrap();
    assert!(!cookie.contains("Max-Age") && !cookie.contains("Expires"));
    let owner = signed_in.cookie();
    assert_ne!(guest, owner);
    site.get("/admin")
        .header("cookie", &owner)
        .send()
        .await
        .expect(200);
    let logout = site
        .post("/logout")
        .header("cookie", &owner)
        .send()
        .await
        .expect(302);
    assert!(
        logout.headers["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    for old in [guest, owner] {
        site.get("/admin")
            .header("cookie", &old)
            .send()
            .await
            .expect(302);
        let info = site
            .get("/api/session/safe/info")
            .header("cookie", &old)
            .send()
            .await
            .expect(200)
            .json();
        assert_eq!(info["access"]["needs_pin"], true);
    }
}

#[tokio::test]
async fn pin_hides_metadata_and_changing_it_revokes_existing_grants() {
    let site = Site::new().await;
    let s = site
        .create(json!({"code":"safe","name":"private title","pin_code":"4371"}))
        .await;
    let uploaded = site
        .post("/safe/upload")
        .owner()
        .files(&[], &[("private-name.txt", "private content")])
        .await
        .expect(200)
        .json();
    let path = uploaded["upload"]["download_url"].as_str().unwrap();
    let page = site.get("/safe").send().await.expect(200).text();
    assert!(!page.contains("private-name") && !page.contains("private title"));
    assert_eq!(site.info("safe").await["uploads"], json!([]));
    site.get(path).send().await.expect(403);
    site.post("/safe/upload")
        .files(&[], &[("blocked", "file")])
        .await
        .expect(403);
    // Reject unauthorised multipart bodies before checking the per-file limit.
    let before = site.stored_files();
    site.post("/safe/upload")
        .files(&[], &[("file.txt", &"x".repeat(1024 * 1024 + 1))])
        .await
        .expect(403);
    assert_eq!(site.stored_files(), before);
    site.post("/safe/verify-pin")
        .json(json!({"pin":"0000"}))
        .await
        .expect(403);
    let unlocked = site
        .post("/safe/verify-pin")
        .json(json!({"pin":"4371"}))
        .await
        .expect(200);
    let res = site
        .get(path)
        .header("cookie", &unlocked.cookie())
        .send()
        .await
        .expect(200);
    assert_eq!(res.text(), "private content");
    assert!(!res.headers.contains_key("access-control-allow-origin"));
    site.post(&format!("/admin/session/{}/edit", s["id"]))
        .owner()
        .json(json!({"pin_code":"3471"}))
        .await
        .expect(200);
    site.get(path)
        .header("cookie", &unlocked.cookie())
        .send()
        .await
        .expect(403);
    site.post("/safe/upload")
        .files(&[("pin", "3471")], &[("allowed", "file")])
        .await
        .expect(200);
    assert_eq!(site.stored_files(), 2);
}

#[tokio::test]
async fn empty_inbox_private_and_paused_links() {
    let site = Site::new().await;
    let s = site
        .create(json!({"code":"inbox","allow_download":false}))
        .await;
    let res = site
        .post("/inbox/upload")
        .files(&[], &[("incoming", "hi")])
        .await
        .expect(200)
        .json();
    assert!(res["upload"].get("download_url").is_none());
    let path = format!("/inbox/download/{}", res["upload_id"]);
    assert_eq!(site.info("inbox").await["uploads"], json!([]));
    assert!(site.info("inbox").await["share"].get("items").is_none());
    site.get(&path).send().await.expect(403);
    site.get(&path).owner().send().await.expect(200);
    site.post(&format!("/admin/session/{}/toggle", s["id"]))
        .owner()
        .send()
        .await
        .expect(200);
    site.post("/inbox/upload")
        .files(&[], &[("blocked", "hello")])
        .await
        .expect(410);
    site.get(&path).owner().send().await.expect(200);
    site.create(json!({"code":"mine","admin_only":true})).await;
    site.get("/mine").send().await.expect(302);
    for path in ["/mine/files/", "/mine/files/index.html?view=grid&item=12"] {
        let response = site.get(path).send().await.expect(302);
        let location = response.headers["location"].to_str().unwrap();
        let target = url::Url::parse(BASE).unwrap().join(location).unwrap();
        assert_eq!(target.path(), "/login");
        assert_eq!(target.query_pairs().next().unwrap().1, path);
    }
    site.get("/mine/files/").owner().send().await.expect(404);
    site.get("/api/session/mine/info").send().await.expect(403);
    site.post("/mine/upload")
        .files(&[], &[("blocked", "file")])
        .await
        .expect(403);
    site.create(json!({"code":"past","expires_at":"2000-01-01T00:00:00Z"}))
        .await;
    assert_eq!(site.info("past").await["share"]["state"], "expired");
    site.post("/past/upload")
        .files(&[], &[("blocked", "file")])
        .await
        .expect(410);
}

#[tokio::test]
async fn link_expiry_preserves_utc_across_offsets_and_legacy_dates() {
    let site = Site::new().await;
    for (code, expiry) in [
        ("offset", "2096-03-01T01:15:00+02:00"),
        ("legacy", "2096-02-29T23:15:00"),
        ("utc", "2096-02-29T23:15:00.000Z"),
    ] {
        site.create(json!({"code":code,"expires_at":expiry})).await;
        assert_eq!(
            site.info(code).await["share"]["expires_at"],
            "2096-02-29T23:15:00Z"
        );
    }
    for expiry in ["2095-02-29T23:15:00Z", "9999-12-31T23:59:59-05:00"] {
        site.post("/admin/session/create")
            .owner()
            .json(json!({"expires_at":expiry}))
            .await
            .expect(400);
    }
}

#[tokio::test]
async fn preferences_search_stars_and_owner_isolation() {
    let site = Site::new().await;
    let share = site.create(json!({"code":"sample"})).await;
    site.post(&format!("/admin/session/{}/star", share["id"]))
        .owner()
        .json(json!({"starred":true}))
        .await
        .expect(200);
    assert!(site.info("sample").await["share"].get("starred").is_none());
    site.post("/admin/preferences")
        .owner()
        .json(json!({"mode":"send","hours":24}))
        .await
        .expect(200);
    let ws = site
        .get("/api/workspace")
        .owner()
        .send()
        .await
        .expect(200)
        .json();
    assert_eq!(ws["user"]["prefs"]["hours"], 24);
    assert_eq!(ws["shares"][0]["starred"], true);
    site.post("/sample/upload")
        .owner()
        .files(&[], &[("roadmap 100%.txt", "doc")])
        .await
        .expect(200);
    let results = site
        .get("/admin/search?q=ROADMAP")
        .owner()
        .send()
        .await
        .expect(200)
        .json();
    assert_eq!(results["results"][0]["name"], "roadmap 100%.txt");
    let other = {
        let db = rusqlite::Connection::open(site.dir.path().join("data/db.sqlite")).unwrap();
        db.execute(
            "INSERT INTO user(username,password_hash) SELECT 'second',password_hash FROM user",
            [],
        )
        .unwrap();
        site.post("/login")
            .form(&[("username", "second"), ("password", PASSWORD)])
            .await
            .expect(302)
            .cookie()
    };
    let other_results = site
        .get("/admin/search?q=ROADMAP")
        .header("cookie", &other)
        .send()
        .await
        .expect(200)
        .json();
    assert_eq!(other_results["results"], json!([]));
    site.post(&format!("/admin/session/{}/delete", share["id"]))
        .header("cookie", &other)
        .send()
        .await
        .expect(403);
    site.post("/admin/uploads/delete")
        .header("cookie", &other)
        .json(json!({"upload_ids":[results["results"][0]["id"]]}))
        .await
        .expect(404);
    assert_eq!(site.stored_files(), 1);
}

#[tokio::test]
async fn share_form_and_api_enforce_the_same_limits() {
    let site = Site::new().await;
    for code in ["AdMiN", "mcp", "a/b", "x", "way-too-long"] {
        site.post("/admin/session/create")
            .owner()
            .json(json!({"custom_code":code}))
            .await
            .expect(400);
    }
    let s = site
        .create(json!({"custom_code":"docs_24-25","allow_upload":false,"pin_code":"6218"}))
        .await;
    for invalid in [
        json!({"remove_pin":"false"}),
        json!({"reset_downloads":1}),
        json!({"admin_only":0}),
        json!({"allow_upload":"true"}),
        json!({"allowed_file_types":false}),
    ] {
        site.post(&format!("/admin/session/{}/edit", s["id"]))
            .owner()
            .json(invalid)
            .await
            .expect(400);
    }
    let result = site.info("docs_24-25").await;
    assert_eq!(result["access"]["needs_pin"], true);
    assert_eq!(result["share"]["allow_upload"], false);
}

#[tokio::test]
async fn pin_limits_apply_per_caller_and_per_share_and_reset_on_rotation() {
    let site = Site::new().await;
    let s = site.create(json!({"code":"safe","pin_code":"8374"})).await;
    let db = rusqlite::Connection::open(Site::config(&site.dir, true).database).unwrap();
    let id = s["id"].as_i64().unwrap();
    let local = format!("pin:{id}:127.0.0.1");
    let global = format!("pin-share:{id}");
    let count = |key: &str| {
        db.query_row(
            "SELECT COALESCE((SELECT count FROM rate_limit WHERE key=?),0)",
            [key],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    let check = |pin: &str| site.post("/safe/verify-pin").json(json!({"pin":pin}));
    check("1234").await.expect(403);
    check("8374").await.expect(200);
    assert_eq!((count(&local), count(&global)), (0, 1));
    db.execute("UPDATE rate_limit SET count=200 WHERE key=?", [&global])
        .unwrap();
    check("8374").await.expect(429);
    assert_eq!(count(&local), 0);
    site.post(&format!("/admin/session/{id}/edit"))
        .owner()
        .json(json!({"pin_code":"9104"}))
        .await
        .expect(200);
    check("9104").await.expect(200);
    assert_eq!(count(&global), 0);
    db.execute(
        "INSERT INTO rate_limit VALUES (?, datetime('now'),10)",
        [&local],
    )
    .unwrap();
    check("9104").await.expect(429);
    assert_eq!(count(&global), 0);
}

#[tokio::test]
async fn login_history_uses_the_peer_address_until_a_proxy_is_configured() {
    let site = Site::new().await;
    site.post("/login")
        .header("x-forwarded-for", "203.0.113.1")
        .form(&[("username", "owner"), ("password", PASSWORD)])
        .await
        .expect(302);
    let response = site
        .get("/api/workspace?view=activity")
        .owner()
        .send()
        .await
        .expect(200)
        .json();
    let latest = &response["events"][0];
    assert_eq!(latest["ip"], "127.0.0.1");
    assert_eq!(latest["actor"], "owner");
    assert_eq!(latest["kind"], "login");
    site.get("/api/workspace?view=activity")
        .send()
        .await
        .expect(401);
}
