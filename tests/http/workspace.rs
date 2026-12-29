use super::*;

#[tokio::test]
async fn navigation_reuses_the_header_and_inline_icons() {
    let site = Site::new().await;
    site.create(json!({"code":"papers","name":"Documents"}))
        .await;
    site.post("/papers/upload")
        .owner()
        .files(&[], &[("draft.txt", "draft")])
        .await
        .expect(200);
    for (url, screen) in [
        ("/admin", "dashboard"),
        ("/admin/files", "files"),
        ("/admin/activity", "activity"),
        ("/admin/settings", "settings"),
        ("/admin/connect", "connect"),
        ("/papers", "upload_page"),
    ] {
        let page = site.get(url).owner().send().await.expect(200).text();
        assert_eq!(page.matches(r#"id="workspace-icons""#).count(), 1);
        assert!(page.contains(r#"id="icon-share-folder""#));
        let panel = site
            .get(url)
            .owner()
            .header("X-FileUpload-Panel", "1")
            .send()
            .await
            .expect(200)
            .text();
        assert!(!panel.contains(r#"id="workspace-icons""#));
        for body in [&page, &panel] {
            assert_eq!(body.matches(r#"class="workspace-bar""#).count(), 1);
            assert!(body.contains(r#"class="brand" href="/""#));
            assert!(body.contains(&format!(r#"data-screen="{screen}" data-user="1""#)));
            assert!(body.contains(r#"class="nav" aria-label="Main""#));
            assert!(body.contains("js/workspace.js"));
            if matches!(screen, "dashboard" | "files") {
                assert!(body.find("tools library-bar").unwrap() < body.find("main-inner").unwrap());
            }
        }
    }
    let guest = site.get("/papers").send().await.expect(200).text();
    assert!(
        guest.contains(r#"class="workspace-bar""#) && guest.contains(r#"id="workspace-icons""#)
    );
    assert!(!guest.contains("data-user=") && !guest.contains("My shares"));
}

#[tokio::test]
async fn launcher_matches_share_codes_and_unicode_without_loading_note_bodies() {
    let site = Site::new().await;
    site.create(json!({"code":"set42","name":"Альбом 100%"}))
        .await;
    site.post("/set42/upload")
        .owner()
        .form(&[
            ("type", "text"),
            ("title", "To do"),
            ("text", "Private content"),
        ])
        .await
        .expect(200);
    for query in ["альбом", "SET42", "100%"] {
        let query = serde_urlencoded::to_string([("q", query)]).unwrap();
        let data = site
            .get(&format!("/admin/search?{query}"))
            .owner()
            .send()
            .await
            .expect(200)
            .json();
        assert_eq!(data["results"][0]["code"], "set42");
        assert_eq!(data["results"][1]["name"], "To do");
    }
    let data = site
        .get("/admin/search?q=private")
        .owner()
        .send()
        .await
        .expect(200)
        .json();
    assert_eq!(data["results"], json!([]));
}

#[tokio::test]
async fn settings_apply_to_new_shares_and_do_not_change_existing_links() {
    let site = Site::new().await;
    site.create(json!({"code":"shared","allow_upload":false}))
        .await;
    let before = site.info("shared").await;
    site.post("/admin/preferences")
        .owner()
        .json(json!({"mode":"collect","hours":24}))
        .await
        .expect(200);
    for url in ["/admin", "/admin/files", "/shared"] {
        let page = site.get(url).owner().send().await.expect(200).text();
        assert!(page.contains(r#"data-mode="collect""#) && page.contains(r#"data-hours="24""#));
    }
    assert_eq!(before, site.info("shared").await);
}

#[tokio::test]
async fn html_approval_is_local_to_a_share_and_cannot_override_public_uploads() {
    let site = Site::new().await;
    let share = site
        .create(json!({"code":"publish","allow_upload":false}))
        .await;
    let saved = site
        .post("/publish/upload")
        .owner()
        .files(&[], &[("index.html", "<p>OK</p>")])
        .await
        .expect(200)
        .json();
    let page = saved["upload"]["open_url"].as_str().unwrap();
    let edit = format!("/admin/upload/{}/edit", saved["upload_id"]);
    assert_eq!(saved["upload"]["runs_unsandboxed"], true);
    assert!(
        !site
            .get(page)
            .send()
            .await
            .expect(200)
            .headers
            .contains_key("content-security-policy")
    );
    let preview = site
        .get(saved["upload"]["inline_url"].as_str().unwrap())
        .send()
        .await
        .expect(200);
    assert!(
        preview.headers["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );
    site.post(&edit)
        .owner()
        .json(json!({"trusted":false}))
        .await
        .expect(200);
    assert!(
        site.get(page).send().await.expect(200).headers["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );
    site.post(&edit)
        .owner()
        .json(json!({"trusted":"yes"}))
        .await
        .expect(400);
    site.post(&edit)
        .owner()
        .json(json!({"trusted":true}))
        .await
        .expect(200);
    let change = format!("/admin/session/{}/edit", share["id"]);
    site.post(&change)
        .owner()
        .json(json!({"allow_upload":true}))
        .await
        .expect(200);
    site.post(&edit)
        .owner()
        .json(json!({"trusted":true}))
        .await
        .expect(400);
    assert!(
        site.get(page).send().await.expect(200).headers["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );
    let to = site
        .create(json!({"code":"others","allow_upload":false}))
        .await;
    let result = site
        .post(&edit)
        .owner()
        .json(json!({"share_id":to["id"],"trusted":true}))
        .await
        .expect(200)
        .json();
    assert_eq!(result["upload"]["trusted"], false);
    assert!(
        site.get("/others/files/index.html")
            .send()
            .await
            .expect(200)
            .headers["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );
}

#[tokio::test]
async fn public_file_preflight_follows_current_permissions() {
    let site = Site::new().await;
    let share = site.create(json!({"code":"assets"})).await;
    let response = site
        .post("/assets/upload")
        .files(&[], &[("a.txt", "testing")])
        .await
        .expect(200)
        .json();
    site.get(&format!("/assets/open/{}", response["upload_id"]))
        .send()
        .await
        .expect(415);
    site.get("/assets/files/").send().await.expect(404);
    let paths = ["/assets/files/a.txt", "/assets/preview/1"];
    for path in paths {
        let res = site.request(Method::OPTIONS, path).send().await.expect(204);
        assert_eq!(res.headers["access-control-allow-origin"], "*");
        assert!(
            res.headers["access-control-allow-headers"]
                .to_str()
                .unwrap()
                .contains("Range")
        );
    }
    site.post(&format!("/admin/session/{}/edit", share["id"]))
        .owner()
        .json(json!({"admin_only":true}))
        .await
        .expect(200);
    for path in paths {
        let res = site.request(Method::OPTIONS, path).send().await.expect(204);
        assert!(!res.headers.contains_key("access-control-allow-origin"));
    }
    assert!(
        site.get(paths[0]).send().await.expect(302).headers["location"]
            .to_str()
            .unwrap()
            .starts_with("/login?next=")
    );
    site.get(paths[0]).owner().send().await.expect(200);
}

#[tokio::test]
async fn restart_repairs_stale_sizes_without_replacing_users_or_files() {
    let site = Site::new().await;
    site.create(json!({"code":"legacy"})).await;
    site.post("/legacy/upload")
        .owner()
        .files(&[], &[("a.txt", "today")])
        .await
        .expect(200);
    let cfg = Site::config(&site.dir, true);
    let db = rusqlite::Connection::open(&cfg.database).unwrap();
    db.execute(
        "UPDATE upload_session SET current_size=1,short_code='a'",
        [],
    )
    .unwrap();
    for _ in 0..2 {
        let mut new_cfg = cfg.clone();
        new_cfg.admin = "changed".into();
        App::open(new_cfg).unwrap();
        let res = site.get("/api/go?code=a").send().await.expect(302);
        assert_eq!(res.headers["location"], "/a");
        site.get("/a").send().await.expect(200);
        assert_eq!(site.info("a").await["share"]["bytes"], 5);
        assert_eq!(
            site.get("/a/files/a.txt").send().await.expect(200).text(),
            "today"
        );
        let count: i64 = db
            .query_row("SELECT count(*) FROM user", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }
}
