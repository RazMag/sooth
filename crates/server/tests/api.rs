//! The API as a browser sees it. Its one machine is this one, with a folder
//! that is empty at first. Whether systemd can be reached makes no difference.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, Response, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use server::{App, Config, Machines, hash_password, router};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

struct Server {
    router: Router,
    shutdown: CancellationToken,
    folder: tempfile::TempDir,
}

impl Server {
    fn start() -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("quadlets")).unwrap();
        let config = Config {
            auth_password_hash: hash_password("right").unwrap(),
            quadlet_dir: Some(folder.path().join("quadlets")),
            path: folder.path().join("config.toml"),
            ..Config::default()
        };
        let shutdown = CancellationToken::new();
        let machines = Machines::start(&config).unwrap();
        let app = Arc::new(App::new(&config, machines, shutdown.clone()));
        let from = MockConnectInfo(SocketAddr::from(([10, 0, 0, 1], 1)));
        Self {
            router: router(app).layer(from),
            shutdown,
            folder,
        }
    }

    async fn ask(&self, request: Request<Body>) -> Response<Body> {
        self.router.clone().oneshot(request).await.unwrap()
    }

    async fn get(&self, path: &str, cookie: &str) -> Response<Body> {
        let request = Request::get(path).header(header::COOKIE, cookie);
        self.ask(request.body(Body::empty()).unwrap()).await
    }

    async fn log_in(&self, password: &str) -> Response<Body> {
        let request = Request::post("/api/session")
            .header("x-sooth-csrf", "1")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "password": password }).to_string()));
        self.ask(request.unwrap()).await
    }

    async fn send(&self, method: &str, path: &str, cookie: &str, body: Value) -> Response<Body> {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::COOKIE, cookie)
            .header("x-sooth-csrf", "1")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()));
        self.ask(request.unwrap()).await
    }

    /// The cookie, as the browser sends it back.
    async fn cookie(&self) -> String {
        let response = self.log_in("right").await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        for part in ["HttpOnly", "SameSite=Strict", "Path=/"] {
            assert!(cookie.contains(part), "{cookie}");
        }
        assert!(!cookie.contains("Secure"), "{cookie}");
        cookie.split(';').next().unwrap().to_string()
    }
}

async fn error(response: Response<Body>) -> (u16, String) {
    let status = response.status().as_u16();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert!(!body["message"].as_str().unwrap().is_empty());
    assert!(body.get("details").is_some());
    (status, body["code"].as_str().unwrap().to_string())
}

fn is(status: u16, code: &str) -> (u16, String) {
    (status, code.to_string())
}

/// The next event, or `None` at the end of the stream.
async fn event(body: &mut Body) -> Option<Value> {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(30), body.frame());
        let data = frame.await.expect("an event in time")?.unwrap();
        let text = String::from_utf8(data.into_data().unwrap().to_vec()).unwrap();
        // Anything else is there to keep the connection open.
        if let Some(json) = text.strip_prefix("data: ") {
            return Some(serde_json::from_str(json).unwrap());
        }
    }
}

#[tokio::test]
async fn only_with_the_password() {
    let server = Server::start();
    for path in [
        "/api/events",
        "/api/session",
        "/api/settings",
        "/api/machines/local/activity",
        "/api/machines/local/secrets/value",
        "/api/machines/local/units/web.container",
        "/api/machines/local/units/web.container/logs",
    ] {
        for cookie in ["", "sooth=", "sooth=guess", "other=x; sooth"] {
            let refused = error(server.get(path, cookie).await).await;
            assert_eq!(refused, is(401, "notLoggedIn"), "{path} {cookie}");
        }
    }
    let wrong = error(server.log_in("wrong").await).await;
    assert_eq!(wrong, is(401, "wrongPassword"));

    let cookie = server.cookie().await;
    let among_others = format!("a=b; {cookie}; c=d");
    let known = server.get("/api/session", &among_others).await;
    assert_eq!(known.status(), StatusCode::NO_CONTENT);
    assert_eq!(server.get("/healthz", "").await.status(), StatusCode::OK);
}

#[tokio::test]
async fn guessing_is_slowed_down() {
    let server = Server::start();
    // More at once than are allowed. The last has the right password, and isn't let in
    // either, or guessing on would pay off. It can't ask after the others: checking
    // them may take longer than it would have to wait.
    let tries = (0..9).map(|i| server.log_in(if i < 8 { "wrong" } else { "right" }));
    let mut answers = futures_util::future::join_all(tries).await;
    let answer = answers.pop().unwrap();
    let refused = |r: &&Response<Body>| r.status() == StatusCode::TOO_MANY_REQUESTS;
    assert_eq!(answers.iter().filter(refused).count(), 3);
    assert!(answer.headers().contains_key(header::RETRY_AFTER));
    assert_eq!(error(answer).await, is(429, "tooManyAttempts"));
}

#[tokio::test]
async fn errors_have_one_shape() {
    let server = Server::start();
    let nothing = server.get("/api/nothing", "").await;
    assert_eq!(error(nothing).await, is(404, "notFound"));

    let post = |csrf: bool, kind: &str, body: &str| {
        let mut request = Request::post("/api/session").header(header::CONTENT_TYPE, kind);
        if csrf {
            request = request.header("x-sooth-csrf", "1");
        }
        request.body(Body::from(body.to_string())).unwrap()
    };
    let json = "application/json";
    let right = r#"{"password":"right"}"#;
    for (request, expected) in [
        // What a form on another site can send.
        (post(false, "text/plain", right), is(403, "noCsrfHeader")),
        (post(false, json, right), is(403, "noCsrfHeader")),
        (post(true, "text/plain", right), is(415, "badRequest")),
        (post(true, json, "{"), is(400, "badRequest")),
        (post(true, json, "{}"), is(422, "badRequest")),
    ] {
        assert_eq!(error(server.ask(request).await).await, expected);
    }
}

#[tokio::test]
async fn units_that_dont_exist() {
    let server = Server::start();
    let cookie = server.cookie().await;
    for path in [
        "/api/machines/nas/units/web.container",
        "/api/machines/local/units/web.container",
        "/api/machines/local/units/..%2Fweb.container",
        "/api/machines/local/units/web.container/logs",
    ] {
        let nothing = error(server.get(path, &cookie).await).await;
        assert_eq!(nothing, is(404, "notFound"), "{path}");
    }
}

#[tokio::test]
async fn changing_a_unit() {
    let server = Server::start();
    let cookie = server.cookie().await;
    for (method, path, right, wrong) in [
        (
            "POST",
            "/actions",
            r#"{"action":"start"}"#,
            r#"{"action":"delete"}"#,
        ),
        (
            "POST",
            "/check",
            r#"{"text":"","place":"here"}"#,
            r#"{"text":""}"#,
        ),
        ("POST", "/move", r#"{"folder":"a","hash":""}"#, "{}"),
        ("POST", "/env", r#"{"text":"","hash":""}"#, r#"{"text":""}"#),
        ("DELETE", "/env", r#"{"written":"a","quadlet":""}"#, "{}"),
        ("DELETE", "", r#"{"hash":"","own":false}"#, r#"{"hash":""}"#),
        ("PUT", "", r#"{"text":"","hash":""}"#, r#"{"text":""}"#),
    ] {
        let ask = |cookie: &str, csrf: bool, body: &str| {
            let mut request = Request::builder()
                .method(method)
                .uri(format!("/api/machines/local/units/web.container{path}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, cookie);
            if csrf {
                request = request.header("x-sooth-csrf", "1");
            }
            server.ask(request.body(Body::from(body.to_string())).unwrap())
        };
        let refused = error(ask("", true, right).await).await;
        assert_eq!(refused, is(401, "notLoggedIn"), "{method} {path}");
        let refused = error(ask(&cookie, false, right).await).await;
        assert_eq!(refused, is(403, "noCsrfHeader"), "{method} {path}");
        let unknown = error(ask(&cookie, true, wrong).await).await;
        assert_eq!(unknown, is(422, "badRequest"), "{method} {path}");
        let nothing = error(ask(&cookie, true, right).await).await;
        assert_eq!(nothing, is(404, "notFound"), "{method} {path}");
    }
}

#[tokio::test]
async fn several_at_once() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let ask = |cookie: &str, csrf: bool, body: &str| {
        let mut request = Request::post("/api/actions")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, cookie);
        if csrf {
            request = request.header("x-sooth-csrf", "1");
        }
        server.ask(request.body(Body::from(body.to_string())).unwrap())
    };
    let two = r#"{"action":"stop","units":[{"machine":"local","file":"a.container"},
        {"machine":"nas","file":"b.container"},{"machine":"nas","file":"b.container"}]}"#;
    let refused = error(ask("", true, two).await).await;
    assert_eq!(refused, is(401, "notLoggedIn"));
    let refused = error(ask(&cookie, false, two).await).await;
    assert_eq!(refused, is(403, "noCsrfHeader"));

    // Each has a result of its own, and only one. Then it ends.
    let mut body = ask(&cookie, true, two).await.into_body();
    let mut results = Vec::new();
    while let Some(result) = event(&mut body).await {
        assert_eq!(result["problem"]["code"], "notFound");
        results.push(result["unit"]["file"].as_str().unwrap().to_string());
    }
    results.sort();
    assert_eq!(results, ["a.container", "b.container"]);
}

#[tokio::test]
async fn usage_is_for_what_is_on_screen() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let path = "/api/machines/local/usage?file=a.container";
    let refused = error(server.get(path, "").await).await;
    assert_eq!(refused, is(401, "notLoggedIn"));
    let nothing = server.get("/api/machines/nas/usage", &cookie).await;
    assert_eq!(error(nothing).await, is(404, "notFound"));
    let many: Vec<_> = (0..201).map(|n| format!("file={n}.container")).collect();
    let many = format!("/api/machines/local/usage?{}", many.join("&"));
    let refused = error(server.get(&many, &cookie).await).await;
    assert_eq!(refused, is(400, "badRequest"));
}

#[tokio::test]
async fn connecting_again() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let retry = |machine: &str, cookie: &str, csrf: bool| {
        let mut request = Request::post(format!("/api/machines/{machine}/retry"));
        if csrf {
            request = request.header("x-sooth-csrf", "1");
        }
        let request = request.header(header::COOKIE, cookie);
        server.ask(request.body(Body::empty()).unwrap())
    };
    let refused = error(retry("local", "", true).await).await;
    assert_eq!(refused, is(401, "notLoggedIn"));
    let refused = error(retry("local", &cookie, false).await).await;
    assert_eq!(refused, is(403, "noCsrfHeader"));
    let nothing = error(retry("nas", &cookie, true).await).await;
    assert_eq!(nothing, is(404, "notFound"));

    let answer = tokio::time::timeout(Duration::from_secs(30), retry("local", &cookie, true));
    assert_eq!(answer.await.unwrap().status(), StatusCode::NO_CONTENT);
    // By now it's known how that went.
    let mut events = server.get("/api/events", &cookie).await.into_body();
    let first = event(&mut events).await.unwrap();
    assert_ne!(first["machines"][0]["link"]["state"], "connecting");
}

#[tokio::test]
async fn events_begin_with_everything() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let response = server.get("/api/events", &cookie).await;
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    let mut body = response.into_body();

    let first = event(&mut body).await.unwrap();
    assert_eq!(first["type"], "snapshot");
    let machine = &first["machines"][0];
    assert_eq!(machine["id"], "local");
    assert_eq!(first["machines"].as_array().unwrap().len(), 1);
    let (mut rev, mut link) = (machine["rev"].clone(), machine["link"].clone());
    while link["state"] == "connecting" {
        let update = event(&mut body).await.unwrap();
        assert_eq!(update["type"], "update");
        assert_eq!(update["machine"], "local");
        assert_eq!(update["since"], rev);
        rev = update["rev"].clone();
        link = update["link"].clone();
    }
    if link["state"] == "offline" {
        assert!(link["since"].as_u64().unwrap() > 1_700_000_000_000);
        assert!(!link["message"].as_str().unwrap().is_empty());
    }
}

#[tokio::test]
async fn events_end_with_the_session() {
    let server = Server::start();
    let (mine, other) = (server.cookie().await, server.cookie().await);
    let mut mine_open = server.get("/api/events", &mine).await.into_body();
    let mut other_open = server.get("/api/events", &other).await.into_body();
    event(&mut mine_open).await.unwrap();
    event(&mut other_open).await.unwrap();

    let logout = Request::delete("/api/session")
        .header("x-sooth-csrf", "1")
        .header(header::COOKIE, &mine);
    let answer = server.ask(logout.body(Body::empty()).unwrap()).await;
    assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    let cookie = answer.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("Max-Age=0"), "{cookie}");

    while event(&mut mine_open).await.is_some() {}
    let refused = error(server.get("/api/session", &mine).await).await;
    assert_eq!(refused, is(401, "notLoggedIn"));

    // The other one goes on, until sooth stops.
    let known = server.get("/api/session", &other).await;
    assert_eq!(known.status(), StatusCode::NO_CONTENT);
    server.shutdown.cancel();
    while event(&mut other_open).await.is_some() {}
}

/// Whether or not the interface was built.
#[tokio::test]
async fn pages_run_nothing_from_elsewhere() {
    let server = Server::start();
    for path in ["/", "/apps/local/web", "/icon.svg"] {
        let page = server.get(path, "").await;
        let policy = page.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(policy.contains("default-src 'none'"), "{policy}");
        assert!(!policy.contains("unsafe"), "{policy}");
        assert_eq!(page.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    }
    // Not the app's start page, which a browser would try to run.
    for path in ["/assets/old-hash.js", "/api", "/api/apps"] {
        let nothing = error(server.get(path, "").await).await;
        assert_eq!(nothing, is(404, "notFound"), "{path}");
    }
}

#[tokio::test]
async fn a_new_unit_needs_a_good_name() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let create = |file: &str, folder: &str, text: &str| {
        let body = serde_json::json!({ "file": file, "folder": folder, "text": text });
        let request = Request::post("/api/machines/local/units")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, &cookie)
            .header("x-sooth-csrf", "1");
        server.ask(request.body(Body::from(body.to_string())).unwrap())
    };
    let good = "[Volume]\n";
    for (file, folder) in [("a.txt", ""), ("../a.volume", ""), ("a.volume", "../b")] {
        let refused = error(create(file, folder, good).await).await;
        assert_eq!(refused, is(400, "badRequest"), "{file} {folder}");
    }
    let refused = error(create("a.volume", "", "nonsense").await).await;
    assert_eq!(refused, is(422, "unreadable"));
}

#[tokio::test]
async fn files_and_folders_stay_inside() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let ask = |method: &str, path: &str, cookie: &str, body: Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/api/machines/local/{path}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, cookie)
            .header("x-sooth-csrf", "1");
        server.ask(request.body(Body::from(body.to_string())).unwrap())
    };
    let hash = "0".repeat(64);
    let file = |path: &str| json!({ "path": path, "text": "", "hash": hash });
    let refused = error(ask("PUT", "files", "", file("a.env")).await).await;
    assert_eq!(refused, is(401, "notLoggedIn"));
    for path in ["../a.env", "/etc/a.env", "a.container", ""] {
        let refused = error(ask("PUT", "files", &cookie, file(path)).await).await;
        assert_eq!(refused, is(400, "badRequest"), "{path}");
    }
    // An env file only goes together with the line for it.
    let refused = error(ask("DELETE", "files", &cookie, file("a.env")).await).await;
    assert_eq!(refused, is(400, "badRequest"));
    let wrong = json!({ "path": "a.env", "text": "A=1\n=2\n", "hash": hash });
    let refused = error(ask("PUT", "files", &cookie, wrong).await).await;
    assert_eq!(refused, is(422, "unreadable"));

    let rename = json!({ "folder": "media", "to": "films" });
    for (method, path) in [("POST", "folders/move"), ("DELETE", "folders")] {
        let refused = error(ask(method, path, &cookie, rename.clone()).await).await;
        assert_eq!(refused, is(404, "notFound"), "{path}");
    }
    let refused = error(
        server
            .get("/api/machines/local/units/a.container/env", &cookie)
            .await,
    );
    assert_eq!(refused.await, is(404, "notFound"));
}

#[tokio::test]
async fn secrets_logins_and_variables() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let ask = async |method: &str, what: &str, body: Value| {
        let path = format!("/api/machines/local/{what}");
        error(server.send(method, &path, &cookie, body).await).await
    };
    let bad = is(400, "badRequest");
    let value = |name: &str, value: &str| json!({ "name": name, "value": value });
    for name in ["", "-x", "a b", "a/b"] {
        assert_eq!(ask("POST", "secrets", value(name, "x")).await, bad);
        assert_eq!(ask("POST", "variables", value(name, "x")).await, bad);
    }
    for (method, what) in [("POST", "secrets"), ("PUT", "secrets")] {
        for wrong in ["", "a\0b", &"x".repeat(512_000)] {
            assert_eq!(ask(method, what, value("a", wrong)).await, bad);
        }
    }
    for (registry, user, password) in [
        ("", "me", "x"),
        ("--help", "me", "x"),
        ("ghcr.io", "", "x"),
        ("ghcr.io", "me", ""),
        ("ghcr.io", "me", "x\ny"),
    ] {
        let login = json!({ "registry": registry, "user": user, "password": password });
        assert_eq!(ask("POST", "registries", login).await, bad);
    }
    // What there is on the machine these tests run on is nobody's business here.
    for (method, what, body) in [
        ("DELETE", "secrets", json!({ "name": "sooth-not-there" })),
        ("PUT", "secrets", value("sooth-not-there", "x")),
        (
            "POST",
            "secrets/value",
            json!({ "name": "sooth-not-there" }),
        ),
        ("DELETE", "variables", json!({ "name": "SOOTH_NOT_THERE" })),
        ("PUT", "variables", value("SOOTH_NOT_THERE", "x")),
        (
            "DELETE",
            "registries",
            json!({ "registry": "nowhere.invalid" }),
        ),
    ] {
        let (status, code) = ask(method, what, body).await;
        // Without systemd, this machine is offline.
        assert!(
            ["offline", "machine", "notFound"].contains(&&*code),
            "{what}: {status} {code}"
        );
    }
}

#[tokio::test]
async fn machines_come_and_go() {
    let server = Server::start();
    let config = server.folder.path().join("config.toml");
    // A password, or it wouldn't be a config that sooth starts with.
    let hash = hash_password("right").unwrap();
    let before = format!("# mine\nauth_password_hash = \"{hash}\"\n");
    std::fs::write(&config, &before).unwrap();
    let cookie = server.cookie().await;
    let mut events = server.get("/api/events", &cookie).await.into_body();
    let names = |event: &Value| {
        let machines = event["machines"].as_array().unwrap().iter();
        machines
            .map(|m| (m["id"].clone(), m["ssh"].clone()))
            .collect::<Vec<_>>()
    };
    let first = event(&mut events).await.unwrap();
    assert_eq!(names(&first), [(json!("local"), Value::Null)]);
    let mut next_list = async || {
        loop {
            let event = event(&mut events).await.unwrap();
            if event["type"] == "snapshot" {
                break names(&event);
            }
        }
    };

    // Nobody answers there, which doesn't matter.
    let ssh = "ssh://nobody@127.0.0.1:1";
    let nas = json!({ "name": "nas", "ssh": ssh });
    let added = server
        .send("POST", "/api/machines", &cookie, nas.clone())
        .await;
    assert_eq!(added.status(), StatusCode::NO_CONTENT);
    let both = [(json!("local"), Value::Null), (json!("nas"), json!(ssh))];
    assert_eq!(next_list().await, both);
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.starts_with(&before) && text.contains(ssh), "{text}");

    for (name, ssh, expected) in [
        ("nas", "other", is(409, "exists")),
        ("other", ssh, is(409, "exists")),
        ("local", "other", is(409, "exists")),
        ("My NAS", "other", is(400, "badRequest")),
        ("other", "-oProxyCommand=x", is(400, "badRequest")),
        ("other", "", is(400, "badRequest")),
    ] {
        let body = json!({ "name": name, "ssh": ssh });
        let refused = server.send("POST", "/api/machines", &cookie, body).await;
        assert_eq!(error(refused).await, expected, "{name} {ssh}");
    }
    assert_eq!(std::fs::read_to_string(&config).unwrap(), text);

    let remove = async |id: &str| {
        let path = format!("/api/machines/{id}");
        server.send("DELETE", &path, &cookie, Value::Null).await
    };
    assert_eq!(error(remove("local").await).await, is(400, "badRequest"));
    assert_eq!(error(remove("none").await).await, is(404, "notFound"));
    assert_eq!(remove("nas").await.status(), StatusCode::NO_CONTENT);
    assert_eq!(next_list().await.len(), 1);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), before);
}

#[tokio::test]
async fn a_config_that_cannot_change() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let config = server.folder.path().join("config.toml");
    std::fs::write(&config, "machines = [").unwrap();
    let body = json!({ "name": "nas", "ssh": "nas" });
    let refused = server.send("POST", "/api/machines", &cookie, body).await;
    assert_eq!(error(refused).await, is(500, "internal"));
    // It isn't there until a restart only.
    let nothing = server.get("/api/machines/nas/usage", &cookie).await;
    assert_eq!(error(nothing).await, is(404, "notFound"));
}

#[tokio::test]
async fn settings_count_at_once() {
    let server = Server::start();
    let config = server.folder.path().join("config.toml");
    let hash = hash_password("right").unwrap();
    let before = format!("# mine\nauth_password_hash = \"{hash}\"\n");
    std::fs::write(&config, &before).unwrap();
    let (cookie, other) = (server.cookie().await, server.cookie().await);
    let now = async || {
        let answer = server.get("/api/settings", &cookie).await;
        let body = answer.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice::<Value>(&body).unwrap()
    };
    let put = async |what: &str, body: Value| {
        let path = format!("/api/settings/{what}");
        server.send("PUT", &path, &cookie, body).await
    };
    let first = now().await;
    assert_eq!(
        (&first["checkHours"], &first["ownAuthor"]),
        (&json!(6), &json!(false))
    );
    assert!(!first.to_string().contains("argon2"));

    let me = json!({ "name": "Me", "email": "me@home" });
    for (what, body) in [
        ("checks", json!({ "hours": 24 })),
        ("author", json!({ "author": me })),
    ] {
        assert_eq!(put(what, body).await.status(), StatusCode::NO_CONTENT);
    }
    let second = now().await;
    assert_eq!(
        (&second["checkHours"], &second["author"]),
        (&json!(24), &me)
    );
    let nobody = json!({ "author": null });
    assert_eq!(put("author", nobody).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(now().await["ownAuthor"], false);
    let text = std::fs::read_to_string(&config).unwrap();
    assert_eq!(
        text,
        format!("{before}\n[image_tags]\npoll_interval_secs = 86400\n")
    );
    for (what, body) in [
        ("checks", json!({ "hours": 0 })),
        ("author", json!({ "author": { "name": "<", "email": "a" } })),
        ("password", json!({ "old": "right", "new": "short" })),
    ] {
        assert_eq!(error(put(what, body).await).await, is(400, "badRequest"));
    }

    let wrong = json!({ "old": "wrong", "new": "better than that" });
    assert_eq!(
        error(put("password", wrong).await).await,
        is(401, "wrongPassword")
    );
    let new = json!({ "old": "right", "new": "better than that" });
    assert_eq!(put("password", new).await.status(), StatusCode::NO_CONTENT);
    // Whoever changed it stays logged in, and nobody else.
    assert_eq!(
        server.get("/api/session", &cookie).await.status(),
        StatusCode::NO_CONTENT
    );
    let others = error(server.get("/api/session", &other).await).await;
    assert_eq!(others, is(401, "notLoggedIn"));
    assert_eq!(
        error(server.log_in("right").await).await,
        is(401, "wrongPassword")
    );
    let again = server.log_in("better than that").await;
    assert_eq!(again.status(), StatusCode::NO_CONTENT);
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.starts_with("# mine\nauth_password_hash = \"$argon2") && !text.contains(&hash));
}

#[tokio::test]
async fn trying_an_address() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let nobody = json!({ "ssh": "ssh://nobody@127.0.0.1:1" });
    let tested = server
        .send("POST", "/api/ssh/test", &cookie, nobody.clone())
        .await;
    assert_eq!(tested.status(), StatusCode::OK);
    let body = tested.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["result"], "failed");
    assert!(!body["message"].as_str().unwrap().is_empty());
    let key = server.send("POST", "/api/ssh/key", &cookie, nobody).await;
    assert_eq!(error(key).await, is(500, "machine"));
    let odd = json!({ "ssh": "-oProxyCommand=x", "fingerprint": "" });
    for (method, path) in [("POST", "/api/ssh/test"), ("PUT", "/api/ssh/key")] {
        let refused = server.send(method, path, &cookie, odd.clone()).await;
        assert_eq!(error(refused).await, is(400, "badRequest"), "{path}");
    }
}

#[tokio::test]
async fn what_comes_from_git() {
    let server = Server::start();
    let cookie = server.cookie().await;
    let machine = "/api/machines/local";
    for path in [
        "/syncs/media-sync.container/edits",
        "/syncs/media-sync.container/access",
        "/syncs/media-sync.container/commits/0123456789abcdef",
        "/units/web.container/history",
        "/units/web.container/look",
        "/units/web.container/generated",
    ] {
        let path = format!("{machine}{path}");
        assert_eq!(
            error(server.get(&path, "").await).await,
            is(401, "notLoggedIn")
        );
        let nothing = error(server.get(&path, &cookie).await).await;
        assert_eq!(nothing, is(404, "notFound"), "{path}");
    }
    let look = format!("{machine}/commits/look");
    for path in ["web.container", "../web.container"] {
        let asked = server.send("POST", &look, &cookie, json!({ "path": path }));
        assert_eq!(error(asked.await).await, is(400, "badRequest"), "{path}");
    }
}
