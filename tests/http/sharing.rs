use super::*;
use std::io::{Cursor, Read};

#[tokio::test]
async fn folder_upload_range_zip_and_downloads() {
    let site = Site::new().await;
    let redirect = site.post("/admin/quick").send().await.expect(302);
    assert_eq!(redirect.headers["location"], "/login");
    site.post("/admin/quick")
        .header("accept", "application/json")
        .files(&[], &[("file.txt", "test")])
        .await
        .expect(401);
    assert_eq!(site.stored_files(), 0);
    let response = site
        .post("/admin/quick")
        .owner()
        .files(
            &[(
                "settings",
                r#"{"code":"docs","name":"Reports","allow_upload":false}"#,
            )],
            &[
                ("docs/отчёт.txt", "report"),
                ("docs/отчёт.txt", "duplicate"),
                ("../../assets/plan.txt", "plan"),
            ],
        )
        .await
        .expect(200)
        .json();
    assert_eq!(response["session"]["items"], 3);
    let info = site.info("docs").await;
    let uploads = info["uploads"].as_array().unwrap();
    assert_eq!(uploads.len(), 3);
    // Items uploaded within the same second keep their original folder order.
    assert_eq!(uploads[0]["name"], "отчёт.txt");
    assert_eq!(uploads[2]["name"], "plan.txt");
    let path = uploads[0]["download_url"].as_str().unwrap();
    let reply = site
        .get(path)
        .header("range", "bytes=1-3")
        .send()
        .await
        .expect(206);
    assert_eq!(reply.text(), "epo");
    assert_eq!(reply.headers["content-range"], "bytes 1-3/6");
    assert_eq!(
        site.get(path)
            .header("range", "bytes=-3")
            .send()
            .await
            .expect(206)
            .text(),
        "ort"
    );
    site.get(path)
        .header("range", "bytes=99-")
        .send()
        .await
        .expect(416);
    let full = site.get(path).send().await.expect(200);
    assert_eq!(full.text(), "report");
    assert!(
        full.headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("filename*=UTF-8''")
    );
    assert_eq!(full.headers["access-control-allow-origin"], "*");
    assert_eq!(
        site.get("/docs/files/assets/plan.txt")
            .send()
            .await
            .expect(200)
            .text(),
        "plan"
    );
    site.post("/docs/upload")
        .files(&[], &[("x", "guest")])
        .await
        .expect(403);
    let ids: Vec<_> = uploads.iter().map(|u| u["id"].clone()).collect();
    let res = site
        .post("/docs/download-batch")
        .form(&[("ids", &json!(ids).to_string())])
        .await
        .expect(200);
    let mut archive = zip::ZipArchive::new(Cursor::new(res.bytes)).unwrap();
    assert_eq!(archive.len(), 3);
    for (name, expected) in [
        ("assets/plan.txt", "plan"),
        ("docs/отчёт.txt", "report"),
        ("docs/отчёт (2).txt", "duplicate"),
    ] {
        let mut text = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, expected);
    }
    assert_eq!(site.info("docs").await["share"]["download_count"], 4);
}

#[tokio::test]
async fn failed_batches_roll_back_and_moves_are_atomic() {
    let site = Site::new().await;
    let files = [("one.png", "one"), ("two.txt", "two")];
    site.post("/admin/quick")
        .owner()
        .files(
            &[("settings", r#"{"code":"failed","max_files":1}"#)],
            &files,
        )
        .await
        .expect(400);
    site.get("/failed").send().await.expect(404);
    assert_eq!(site.stored_files(), 0);
    site.create(json!({"code":"source"})).await;
    let target = site
        .create(json!({"code":"target","allowed_file_types":"image"}))
        .await;
    site.post("/source/upload")
        .files(&[], &files)
        .await
        .expect(200);
    let source = site.info("source").await;
    let uploads = source["uploads"].as_array().unwrap();
    let image_id = &uploads.iter().find(|i| i["name"] == "one.png").unwrap()["id"];
    let ids = uploads.iter().map(|i| i["id"].clone()).collect::<Vec<_>>();
    site.post("/admin/uploads/move")
        .owner()
        .json(json!({"share_id":target["id"],"upload_ids":ids}))
        .await
        .expect(400);
    assert_eq!(site.info("source").await["share"]["bytes"], 6);
    assert_eq!(site.info("target").await["share"]["items"], 0);
    site.post("/admin/uploads/move")
        .owner()
        .json(json!({"share_id":target["id"],"upload_ids":[image_id,image_id]}))
        .await
        .expect(200);
    assert_eq!(site.info("target").await["share"]["bytes"], 3);
    site.post("/target/upload")
        .files(&[], &[("a.png", &"a".repeat(1024 * 1024 + 1))])
        .await
        .expect(413);
    assert_eq!(site.stored_files(), 2);
    site.post("/admin/uploads/delete")
        .owner()
        .json(json!({"upload_ids":ids}))
        .await
        .expect(200);
    assert_eq!(site.stored_files(), 0);
}

#[tokio::test]
async fn notes_links_html_and_expiring_files() {
    let site = Site::new().await;
    site.create(json!({"code":"demo"})).await;
    site.post("/demo/upload")
        .form(&[("type", "url"), ("url", "javascript:invalid")])
        .await
        .expect(400);
    site.post("/demo/upload")
        .form(&[("type", "url"), ("url", "https://example.com")])
        .await
        .expect(200);
    let note = "Здравствуйте".repeat(50);
    let saved = site
        .post("/demo/upload")
        .form(&[("type", "text"), ("text", &note)])
        .await
        .expect(200)
        .json();
    assert_eq!(
        site.get(saved["upload"]["inline_url"].as_str().unwrap())
            .send()
            .await
            .expect(200)
            .text(),
        note
    );
    let file = site
        .post("/demo/upload")
        .files(&[], &[("folder/page.html", "<h1>Page</h1>")])
        .await
        .expect(200)
        .json();
    let url = file["upload"]["open_url"].as_str().unwrap();
    let page = site.get(url).send().await.expect(200);
    let csp = page.headers["content-security-policy"].to_str().unwrap();
    assert!(csp.starts_with("sandbox") && !csp.contains("allow-same-origin"));
    site.post(&format!("/admin/upload/{}/edit", file["upload_id"]))
        .owner()
        .json(json!({"expires_at":"2000-01-01T00:00:00Z"}))
        .await
        .expect(200);
    site.get(url).send().await.expect(404);
    let reply = site
        .post("/admin/purge-expired")
        .owner()
        .send()
        .await
        .expect(200);
    assert_eq!(reply.json()["removed"], 1);
    assert_eq!(site.stored_files(), 0);
}

#[tokio::test]
async fn relative_assets_prefer_the_exact_path_and_respect_expiry() {
    let site = Site::new().await;
    site.create(json!({"code":"pages"})).await;
    site.post("/pages/upload")
        .files(
            &[],
            &[
                ("style.css", "root"),
                ("site/style.css", "v1"),
                ("site/style.css", "v2"),
            ],
        )
        .await
        .expect(200);
    let root = "/pages/files/style.css";
    let nested = "/pages/files/site/style.css";
    assert_eq!(site.get(root).send().await.expect(200).text(), "root");
    assert_eq!(site.get(nested).send().await.expect(200).text(), "v2");
    let db = rusqlite::Connection::open(Site::config(&site.dir, true).database).unwrap();
    db.execute(
        "UPDATE upload SET expires_at='2000-01-01 00:00:00' WHERE id=(SELECT max(id) FROM upload)",
        [],
    )
    .unwrap();
    site.get(nested).send().await.expect(404);
    assert_eq!(site.get(root).send().await.expect(200).text(), "root");
}

#[tokio::test]
async fn limited_downloads_are_reserved_atomically() {
    let site = Site::new().await;
    site.create(json!({"code":"limited","max_downloads":1}))
        .await;
    let upload = site
        .post("/limited/upload")
        .files(&[], &[("file.txt", "abc"), ("other.txt", "second")])
        .await
        .expect(200)
        .json();
    let s = site.info("limited").await;
    let items = s["uploads"].as_array().unwrap();
    let path = items[0]["download_url"].as_str().unwrap();
    assert_eq!(s["access"]["limited"], true);
    assert_eq!(upload["upload"]["download_url"], path);
    assert!(upload["upload"].get("inline_url").is_none());
    assert!(items[0].get("inline_url").is_none());
    site.get("/limited/files/file.txt").send().await.expect(403);
    let preview = format!("/limited/preview/{}", items[0]["id"]);
    site.get(&preview).send().await.expect(403);
    site.get(&preview).owner().send().await.expect(200);
    let ids = json!([items[0]["id"], items[1]["id"]]);
    site.post("/limited/download-batch")
        .json(json!({"upload_ids":ids}))
        .await
        .expect(400);
    site.request(Method::HEAD, path).send().await.expect(200);
    site.get(path).owner().send().await.expect(200);
    let (a, b) = tokio::join!(site.get(path).send(), site.get(path).send());
    let mut outcomes = [a.status, b.status];
    outcomes.sort();
    assert_eq!(outcomes, [200, 410]);
    assert_eq!(site.info("limited").await["share"]["state"], "exhausted");
}

#[tokio::test]
async fn limited_notes_links_and_archives() {
    let site = Site::new().await;
    site.create(json!({"code":"bounded","max_downloads":2}))
        .await;
    let note = "Private text".repeat(90);
    let link = "https://example.org/hidden";
    let saved = site
        .post("/bounded/upload")
        .owner()
        .form(&[("type", "text"), ("text", &note)])
        .await
        .expect(200)
        .json();
    site.post("/bounded/upload")
        .owner()
        .form(&[("type", "url"), ("url", link)])
        .await
        .expect(200);
    let info = site.info("bounded").await;
    assert!(!info.to_string().contains("Private text") && !info.to_string().contains(link));
    let preview = saved["upload"]["inline_url"].as_str().unwrap();
    site.get(preview).send().await.expect(403);
    assert_eq!(
        site.get(preview).owner().send().await.expect(200).text(),
        note
    );
    let ids: Vec<_> = info["uploads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["id"].clone())
        .collect();
    let reply = site
        .post("/bounded/download-batch")
        .header("accept-encoding", "gzip")
        .json(json!({"upload_ids":ids}))
        .await
        .expect(200);
    assert!(!reply.headers.contains_key("content-encoding"));
    let mut zip = zip::ZipArchive::new(Cursor::new(reply.bytes)).unwrap();
    let mut text = String::new();
    for index in 0..zip.len() {
        zip.by_index(index)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
    }
    assert_eq!(text, note + link);
    assert_eq!(site.info("bounded").await["share"]["state"], "exhausted");
}

#[tokio::test]
async fn cumulative_quota_and_unmodified_file_streams() {
    let site = Site::new().await;
    site.create(json!({"code":"docs","max_size_mb":1})).await;
    let large = "0123456789".repeat(60_000);
    site.post("/docs/upload")
        .files(&[], &[("first.txt", &large), ("second.txt", &large)])
        .await
        .expect(400);
    assert_eq!(site.stored_files(), 0);
    assert_eq!(site.info("docs").await["share"]["bytes"], 0);
    let response = site
        .post("/docs/upload")
        .files(&[], &[("data.txt", &large)])
        .await
        .expect(200)
        .json();
    let path = response["upload"]["download_url"].as_str().unwrap();
    let reply = site
        .get(path)
        .header("accept-encoding", "gzip")
        .send()
        .await
        .expect(200);
    assert!(!reply.headers.contains_key("content-encoding"));
    assert_eq!(reply.headers["content-length"], "600000");
    assert_eq!(reply.text(), large);
    site.post("/docs/upload")
        .files(&[], &[("another.txt", &large)])
        .await
        .expect(400);
    assert_eq!(site.stored_files(), 1);
    let stats = site
        .get("/api/workspace?view=settings")
        .owner()
        .send()
        .await
        .expect(200)
        .json();
    assert_eq!(stats["settings"]["storage"]["bytes"], 600000);
}

#[tokio::test]
async fn pausing_a_share_discards_in_flight_uploads() {
    use tokio::{
        sync::mpsc,
        time::{Duration, timeout},
    };
    use tokio_stream::wrappers::ReceiverStream;
    let site = Site::new().await;
    let s = site.create(json!({"code":"drop"})).await;
    let (sender, receiver) = mpsc::channel::<std::io::Result<&'static str>>(1);
    let request = site
        .post("/drop/upload")
        .header("content-type", "multipart/form-data; boundary=part")
        .body(Body::from_stream(ReceiverStream::new(receiver)));
    let change = async {
        sender.send(Ok("--part\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.jpg\"\r\n\r\npartial data")).await.unwrap();
        timeout(Duration::from_secs(5), async {
            while site.stored_files() == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("upload did not start");
        site.post(&format!("/admin/session/{}/toggle", s["id"]))
            .owner()
            .send()
            .await
            .expect(200);
        sender
            .send(Ok("remaining data\r\n--part--\r\n"))
            .await
            .unwrap();
        drop(sender);
    };
    let (response, _) = tokio::join!(request, change);
    response.expect(410);
    assert_eq!(site.stored_files(), 0);
    let data = site
        .get("/api/session/drop/info")
        .owner()
        .send()
        .await
        .expect(200)
        .json();
    assert_eq!(data["uploads"], json!([]));
    assert_eq!(data["share"]["bytes"], 0);
}

#[tokio::test]
async fn simultaneous_uploads_cannot_exceed_the_last_slot() {
    let site = Site::new().await;
    site.create(json!({"code":"drop","max_files":1})).await;
    let (a, b) = tokio::join!(
        site.post("/drop/upload").files(&[], &[("one.txt", "abc")]),
        site.post("/drop/upload").files(&[], &[("two.txt", "xyz")])
    );
    let mut statuses = [a.status, b.status];
    statuses.sort();
    assert_eq!(statuses, [200, 400]);
    assert_eq!(site.stored_files(), 1);
    assert_eq!(site.info("drop").await["share"]["bytes"], 3);
}

#[tokio::test]
async fn missing_bytes_do_not_consume_a_download_or_a_zip_slot() {
    let site = Site::new().await;
    site.create(json!({"code":"docs","max_downloads":2})).await;
    site.post("/docs/upload")
        .owner()
        .files(&[], &[("one.txt", "1"), ("two.txt", "2")])
        .await
        .expect(200);
    let config = Site::config(&site.dir, true);
    let db = rusqlite::Connection::open(config.database).unwrap();
    let name: String = db
        .query_row(
            "SELECT filename FROM upload WHERE original_filename='two.txt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    std::fs::remove_file(config.uploads.join(name)).unwrap();
    let info = site.info("docs").await;
    let uploads = &info["uploads"];
    site.get(uploads[1]["download_url"].as_str().unwrap())
        .send()
        .await
        .expect(404);
    site.post("/docs/download-batch")
        .json(json!({"upload_ids":[uploads[0]["id"],uploads[1]["id"]]}))
        .await
        .expect(404);
    assert_eq!(site.info("docs").await["share"]["download_count"], 0);
    assert_eq!(
        db.query_row("SELECT sum(download_count) FROM upload", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
