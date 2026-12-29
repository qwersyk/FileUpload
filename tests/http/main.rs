//! Exercise the same router and SQLite schema as the binary, with isolated storage.
use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Method, Request, request::Builder},
};
use fileupload::{App, Config, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};
use tower::ServiceExt;

const PASSWORD: &str = "for local tests only";
const BASE: &str = "http://localhost:3000";

struct Site {
    dir: TempDir,
    router: Router,
    owner: String,
}

struct Call<'a> {
    site: &'a Site,
    request: Builder,
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    bytes: Vec<u8>,
}

impl Reply {
    fn expect(self, status: u16) -> Self {
        assert_eq!(
            self.status,
            status,
            "{}",
            self.text().chars().take(350).collect::<String>()
        );
        self
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap()
    }
    fn cookie(&self) -> String {
        self.headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string()
    }
}

impl Site {
    async fn new() -> Self {
        Self::configured(true).await
    }
    fn config(dir: &TempDir, mcp: bool) -> Config {
        Config {
            bind: "127.0.0.1:3000".parse().unwrap(),
            database: dir.path().join("data/db.sqlite"),
            uploads: dir.path().join("uploads"),
            public_url: Some(BASE.into()),
            passkey_origins: vec![BASE.into()],
            max_upload: 1024 * 1024,
            max_text: 4096,
            code_length: 10,
            proxy_hops: 0,
            secure_cookie: false,
            mcp,
            admin: "owner".into(),
            password: Some(PASSWORD.into()),
        }
    }

    async fn configured(mcp: bool) -> Self {
        let dir = tempdir().unwrap();
        let config = Self::config(&dir, mcp);
        let mut site = Self {
            dir,
            router: router(App::open(config).unwrap()),
            owner: String::new(),
        };
        site.owner = site.login().await.cookie();
        site
    }
    fn get(&self, uri: &str) -> Call<'_> {
        self.request(Method::GET, uri)
    }
    fn post(&self, uri: &str) -> Call<'_> {
        self.request(Method::POST, uri)
    }
    fn request(&self, method: Method, uri: &str) -> Call<'_> {
        Call {
            site: self,
            request: Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "localhost:3000"),
        }
    }
    async fn login(&self) -> Reply {
        self.post("/login")
            .form(&[
                ("username", "owner"),
                ("password", PASSWORD),
                ("next", "//external.example"),
            ])
            .await
            .expect(302)
    }
    async fn create(&self, body: Value) -> Value {
        self.post("/admin/session/create")
            .owner()
            .json(body)
            .await
            .expect(200)
            .json()["session"]
            .clone()
    }
    async fn info(&self, code: &str) -> Value {
        self.get(&format!("/api/session/{code}/info"))
            .send()
            .await
            .expect(200)
            .json()
    }
    fn stored_files(&self) -> usize {
        std::fs::read_dir(self.dir.path().join("uploads"))
            .unwrap()
            .filter(|f| f.as_ref().unwrap().path().is_file())
            .count()
    }
}

impl Call<'_> {
    fn header(mut self, name: &str, value: &str) -> Self {
        self.request = self.request.header(name, value);
        self
    }
    fn owner(self) -> Self {
        let cookie = &self.site.owner;
        self.header("cookie", cookie)
    }
    fn bearer(self, token: &str) -> Self {
        self.header("authorization", &format!("Bearer {token}"))
    }
    async fn body(self, body: Body) -> Reply {
        let res = self
            .site
            .router
            .clone()
            .oneshot(self.request.body(body).unwrap())
            .await
            .unwrap();
        let (parts, body) = res.into_parts();
        Reply {
            status: parts.status.as_u16(),
            headers: parts.headers,
            bytes: body.collect().await.unwrap().to_bytes().to_vec(),
        }
    }
    async fn send(self) -> Reply {
        self.body(Body::empty()).await
    }
    async fn json(self, data: Value) -> Reply {
        self.header("content-type", "application/json")
            .body(Body::from(data.to_string()))
            .await
    }
    async fn form(self, fields: &[(&str, &str)]) -> Reply {
        self.header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(serde_urlencoded::to_string(fields).unwrap()))
            .await
    }
    async fn files(self, fields: &[(&str, &str)], items: &[(&str, &str)]) -> Reply {
        let mut body = String::new();
        for (key, value) in fields {
            body.push_str(&format!(
                "--test\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
            ));
        }
        for (path, text) in items {
            let name = path.rsplit('/').next().unwrap();
            body.push_str(&format!(
                "--test\r\nContent-Disposition: form-data; name=\"relative_path\"\r\n\r\n{path}\r\n"
            ));
            body.push_str(&format!("--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n{text}\r\n"));
        }
        body.push_str("--test--\r\n");
        self.header("content-type", "multipart/form-data; boundary=test")
            .body(Body::from(body))
            .await
    }
}

mod access;
mod mcp;
mod sharing;
mod workspace;
