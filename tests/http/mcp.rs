use super::*;

fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
}
async fn tool(site: &Site, token: &str, name: &str, args: Value) -> Value {
    let request = rpc("tools/call", json!({"name":name,"arguments":args}));
    site.post("/mcp")
        .bearer(token)
        .json(request)
        .await
        .expect(200)
        .json()["result"]
        .clone()
}

#[tokio::test]
async fn invalid_token_options_do_not_issue_credentials() {
    let site = Site::new().await;
    for data in [
        json!({"name":"test","write":"false"}),
        json!({"name":"test","expires_days":-1}),
        json!({"name":"test","expires_days":"later"}),
        json!({"name":"test","expires_days":3651}),
        json!({"name":"test","expires_days":0.1}),
    ] {
        let response = site
            .post("/admin/tokens/create")
            .owner()
            .json(data)
            .await
            .expect(400)
            .json();
        assert!(response["error"].is_string());
        assert!(response.get("token").is_none());
    }
}

#[tokio::test]
async fn mcp_requires_a_token_and_limits_visible_tools() {
    let site = Site::new().await;
    let list = rpc("tools/list", json!({}));
    let unauthorized = site
        .post("/mcp")
        .owner()
        .json(list.clone())
        .await
        .expect(401);
    assert!(
        unauthorized.headers["www-authenticate"]
            .to_str()
            .unwrap()
            .contains("oauth-protected-resource")
    );
    let token = site
        .post("/admin/tokens/create")
        .owner()
        .json(json!({"name":"reader"}))
        .await
        .expect(200)
        .json();
    let secret = token["token"].as_str().unwrap();
    site.post("/mcp")
        .header("origin", "https://different.example")
        .bearer(secret)
        .json(list.clone())
        .await
        .expect(403);
    let result = site
        .post("/mcp")
        .bearer(secret)
        .json(list.clone())
        .await
        .expect(200)
        .json();
    let tools = result["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "search"));
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true)
    );
    assert_eq!(
        tool(&site, secret, "create_share", json!({})).await["isError"],
        true
    );
    site.post(&format!("/admin/tokens/{}/revoke", token["id"]))
        .owner()
        .send()
        .await
        .expect(200);
    site.post("/mcp")
        .bearer(secret)
        .json(list)
        .await
        .expect(401);
}

#[tokio::test]
async fn mcp_write_tools_roundtrip() {
    let site = Site::new().await;
    let token = site
        .post("/admin/tokens/create")
        .owner()
        .json(json!({"name":"writer","write":true}))
        .await
        .expect(200)
        .json();
    let key = token["token"].as_str().unwrap();
    let result = tool(&site, key, "create_share", json!({"code":"kit"})).await;
    assert_eq!(result["structuredContent"]["allow_upload"], false);
    for (name, data) in [
        (
            "add_text",
            json!({"code":"kit","text":"design review","title":"Note"}),
        ),
        (
            "add_link",
            json!({"code":"kit","url":"https://example.com/"}),
        ),
        (
            "upload_file",
            json!({"code":"kit","folder":"site","filename":"page.html","content_base64":"aGVsbG8="}),
        ),
    ] {
        assert_eq!(tool(&site, key, name, data).await["isError"], false);
    }
    let html = site
        .get("/kit/files/site/page.html")
        .send()
        .await
        .expect(200);
    assert_eq!(html.text(), "hello");
    assert!(
        html.headers["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );
    let found = tool(&site, key, "search", json!({"query":"review"})).await;
    let id = &found["structuredContent"]["results"][0]["id"];
    let listing = tool(&site, key, "get_share", json!({"code":"kit"})).await;
    assert!(!listing.to_string().contains("design review"));
    let page = tool(
        &site,
        key,
        "read_item",
        json!({"id":id,"offset":7,"max_chars":3}),
    )
    .await;
    assert!(!page.to_string().contains("design review"));
    assert_eq!(page["structuredContent"]["text"], "rev");
    assert_eq!(
        tool(&site, key, "fetch", json!({"id":id})).await["structuredContent"]["text"],
        "design review"
    );
    assert_eq!(
        tool(&site, key, "read_item", json!({"id":id,"offset":-1})).await["isError"],
        true
    );
    assert_eq!(
        tool(&site, key, "storage_stats", json!({})).await["structuredContent"]["items"],
        3
    );
    assert_eq!(
        tool(&site, key, "update_item", json!({"id":id,"name":"Review"})).await["structuredContent"]
            ["name"],
        "Review"
    );
    assert_eq!(
        tool(&site, key, "delete_item", json!({"id":id})).await["isError"],
        false
    );
    assert_eq!(
        tool(
            &site,
            key,
            "update_share",
            json!({"code":"kit","name":"Folder"})
        )
        .await["isError"],
        false
    );
    assert_eq!(
        tool(&site, key, "get_share", json!({"code":"kit"})).await["structuredContent"]["name"],
        "Folder"
    );
    assert_eq!(
        tool(&site, key, "list_shares", json!({})).await["structuredContent"]["shares"][0]["items"],
        2
    );
    assert_eq!(
        tool(&site, key, "delete_share", json!({"code":"kit"})).await["isError"],
        false
    );
    assert_eq!(site.stored_files(), 0);
}

#[tokio::test]
async fn oauth_binds_consent_to_the_session_and_rotates_credentials() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};
    let site = Site::new().await;
    let resource = site
        .get("/.well-known/oauth-protected-resource/mcp")
        .send()
        .await
        .expect(200)
        .json();
    assert_eq!(resource["resource"], format!("{BASE}/mcp"));
    site.post("/oauth/register")
        .json(json!({"redirect_uris":["http://example.org/cb"]}))
        .await
        .expect(400);
    let redirect = "https://app.example/callback";
    let client = site
        .post("/oauth/register")
        .json(json!({"client_name":"demo","redirect_uris":[redirect]}))
        .await
        .expect(201)
        .json();
    let cid = client["client_id"].as_str().unwrap();
    let verifier = "v".repeat(64);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    let authorize = format!(
        "/oauth/authorize?response_type=code&client_id={cid}&redirect_uri={redirect}&scope=files.read%20files.write&state=state&code_challenge_method=S256&code_challenge={challenge}&resource={BASE}/mcp"
    );
    site.get(&authorize).send().await.expect(302);
    let page = site.get(&authorize).owner().send().await.expect(200).text();
    let ticket = page
        .split("name=\"ticket\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let decision = [("ticket", ticket), ("decision", "allow")];
    let wrong_session = site.login().await.cookie();
    site.post("/oauth/authorize")
        .header("cookie", &wrong_session)
        .form(&decision)
        .await
        .expect(400);
    let approval = site
        .post("/oauth/authorize")
        .owner()
        .form(&decision)
        .await
        .expect(302);
    site.post("/oauth/authorize")
        .owner()
        .form(&decision)
        .await
        .expect(400);
    let url = url::Url::parse(approval.headers["location"].to_str().unwrap()).unwrap();
    let query = url
        .query_pairs()
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(query["state"], "state");
    assert_eq!(query["iss"], BASE);
    let exchange = [
        ("client_id", cid),
        ("grant_type", "authorization_code"),
        ("redirect_uri", redirect),
        ("code", query["code"].as_ref()),
        ("code_verifier", verifier.as_str()),
    ];
    let (a, b) = tokio::join!(
        site.post("/oauth/token").form(&exchange),
        site.post("/oauth/token").form(&exchange)
    );
    let (accepted, denied) = if a.status == 200 { (a, b) } else { (b, a) };
    let tokens = accepted.expect(200).json();
    assert_eq!(denied.expect(400).json()["error"], "invalid_grant");
    assert_eq!(tokens["scope"], "files.read");
    site.post("/oauth/token").form(&exchange).await.expect(400);
    let connections = || async {
        site.get("/api/workspace?view=connect")
            .owner()
            .send()
            .await
            .expect(200)
            .json()
    };
    let before = connections().await;
    site.post("/admin/tokens/create")
        .owner()
        .json(json!({"name":"other device"}))
        .await
        .expect(200);
    let refresh = [
        ("grant_type", "refresh_token"),
        ("client_id", cid),
        ("refresh_token", tokens["refresh_token"].as_str().unwrap()),
    ];
    let mut escalation = refresh.to_vec();
    escalation.push(("scope", "files.write"));
    site.post("/oauth/token")
        .form(&escalation)
        .await
        .expect(400);
    let (a, b) = tokio::join!(
        site.post("/oauth/token").form(&refresh),
        site.post("/oauth/token").form(&refresh)
    );
    let (accepted, denied) = if a.status == 200 { (a, b) } else { (b, a) };
    let next = accepted.expect(200).json();
    assert_eq!(denied.expect(400).json()["error"], "invalid_grant");
    let after = connections().await;
    assert_eq!(after["apps"][0]["id"], before["apps"][0]["id"]);
    assert_eq!(
        after["apps"][0]["created_at"],
        before["apps"][0]["created_at"]
    );
    site.post("/oauth/token").form(&refresh).await.expect(400);
    let msg = rpc("initialize", json!({"protocolVersion":"2025-06-18"}));
    site.post("/mcp")
        .bearer(tokens["access_token"].as_str().unwrap())
        .json(msg.clone())
        .await
        .expect(401);
    let access = next["access_token"].as_str().unwrap();
    let session = site
        .post("/mcp")
        .bearer(access)
        .json(msg.clone())
        .await
        .expect(200);
    assert_eq!(session.json()["result"]["protocolVersion"], "2025-06-18");
    site.post(&format!("/admin/tokens/{}/revoke", before["apps"][0]["id"]))
        .owner()
        .send()
        .await
        .expect(200);
    site.post("/mcp").bearer(access).json(msg).await.expect(401);
    site.post("/oauth/token")
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", cid),
            ("refresh_token", next["refresh_token"].as_str().unwrap()),
        ])
        .await
        .expect(400);
    assert_eq!(connections().await["personal"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn mcp_can_be_disabled() {
    let site = Site::configured(false).await;
    site.get("/.well-known/oauth-authorization-server")
        .send()
        .await
        .expect(404);
    site.post("/oauth/register")
        .json(json!({}))
        .await
        .expect(404);
    let mcp = site.post("/mcp").owner().json(json!({})).await;
    assert!(matches!(mcp.status, 404 | 405));
    site.post("/admin/tokens/create")
        .owner()
        .json(json!({"name":"inactive"}))
        .await
        .expect(404);
    let data = site
        .get("/api/workspace")
        .owner()
        .send()
        .await
        .expect(200)
        .json();
    assert_eq!(data["user"]["mcp"], false);
}

#[tokio::test]
async fn mcp_validates_requests_and_accepts_notifications() {
    let site = Site::new().await;
    let token = site
        .post("/admin/tokens/create")
        .owner()
        .json(json!({"name":"reader"}))
        .await
        .expect(200)
        .json();
    let secret = token["token"].as_str().unwrap();
    let invalid = site
        .post("/mcp")
        .bearer(secret)
        .json(json!({"jsonrpc":"2.0","id":4}))
        .await
        .expect(200)
        .json();
    assert_eq!(invalid["error"]["code"], -32600);
    let ping = site
        .post("/mcp")
        .bearer(secret)
        .json(json!({"jsonrpc":"2.0","id":5,"method":"ping"}))
        .await
        .expect(200)
        .json();
    assert_eq!(ping["result"], json!({}));
    site.post("/mcp")
        .bearer(secret)
        .json(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .await
        .expect(202);
}

#[tokio::test]
async fn modern_mcp_checks_headers_and_marks_permission_dependent_results_private() {
    const VERSION: &str = "2026-07-28";
    let site = Site::new().await;
    let token = site
        .post("/admin/tokens/create")
        .owner()
        .json(json!({"name":"reader"}))
        .await
        .expect(200)
        .json();
    let secret = token["token"].as_str().unwrap();
    let meta = json!({"io.modelcontextprotocol/protocolVersion":VERSION});
    for method in ["server/discover", "tools/list", "tools/call"] {
        let mut req = site
            .post("/mcp")
            .bearer(secret)
            .header("mcp-protocol-version", VERSION)
            .header("mcp-method", method);
        let mut params = json!({"_meta":meta});
        if method == "tools/call" {
            req = req.header("mcp-name", "storage_stats");
            params["name"] = json!("storage_stats");
        }
        let res = req.json(rpc(method, params)).await.expect(200).json();
        let data = &res["result"];
        assert_eq!(data["resultType"], "complete");
        if method == "tools/call" {
            assert_eq!(data["structuredContent"]["items"], 0);
        } else {
            assert_eq!(data["cacheScope"], "private");
            assert_eq!(data["ttlMs"], 0);
        }
    }
    site.post("/mcp")
        .bearer(secret)
        .header("mcp-protocol-version", VERSION)
        .header("mcp-method", "tools/list")
        .json(rpc("server/discover", json!({"_meta":meta})))
        .await
        .expect(400);
}
