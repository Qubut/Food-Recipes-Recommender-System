//! Routes, refusals, headers, pages and accounts over HTTP, against the Worker as Cloudflare's own
//! runtime executes it. `SITE` is its address, `STORE` the folder of its local database and `PAGES`
//! the address of the Worker that draws the pages; the `check-service` command starts both with an
//! empty database and sets all three.
//!
//! All tests share the Workers one after another, so each signs up names of its own.

use std::borrow::Cow;
use std::path::Path;
use std::sync::LazyLock;

use assistant::Assistant;
use assistant::api::Found;
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ureq::http::{HeaderMap, Request, header};

const BODY_LIMIT: usize = 64 * 1024;
const PASSWORD: &str = "correct horse battery";
const OTHER_PASSWORD: &str = "another long password";
const NONE: Value = Value::Null;

/// The dish with number 3, as the Worker's own copy of the catalogue has it.
static DISH: LazyLock<Found> = LazyLock::new(|| {
    let packed = std::fs::read("../../artifacts/assistant.bin").expect("the packed assistant");
    let assistant = Assistant::from_bytes(&packed).expect("the packed assistant");
    assistant.catalogue_entry(3).expect("dish 3")
});

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is set by `check-service`"))
}

/// Stands in for the browser's slow derivation; the Worker only sees 32 bytes either way.
fn key(password: &str) -> String {
    format!("{:x}", Sha256::digest(password))
}

/// Signs up or logs in at `uri` and returns the visitor holding the new session.
fn enter(uri: &str, username: &str) -> Visitor {
    let form = json!({"username": username, "key": key(PASSWORD)});
    let reply = GUEST.send("POST", uri, form);
    assert_eq!(reply.status, 200, "{}", reply.text);
    Visitor::with(reply.session())
}

fn sign_up(username: &str) -> Visitor {
    enter("/api/signup", username)
}

/// The Worker's database file, which it keeps open at the same time.
fn database() -> Connection {
    let folder = Path::new(&variable("STORE")).join("v3/d1/miniflare-D1DatabaseObject");
    let files = std::fs::read_dir(folder).expect("the database folder");
    let files = files.map(|file| file.expect("a file").path());
    let mut files = files.filter(|file| file.extension().is_some_and(|kind| kind == "sqlite"));
    let holds = |database: &Connection| database.prepare("SELECT 1 FROM account").is_ok();
    let database = files.find_map(|file| Connection::open(file).ok().filter(holds));
    database.expect("the Worker's database")
}

/// The number of the account with this name.
fn number(username: &str) -> i64 {
    let sql = "SELECT id FROM account WHERE username = ?";
    let number = database().query_row(sql, [username], |row| row.get(0));
    number.expect("the account")
}

/// Rows of a query about one account, whose number is the parameter.
fn rows(account: i64, sql: &str) -> Vec<(String, i64)> {
    let database = database();
    let mut query = database.prepare(sql).expect("a query");
    let rows = query.query_map([account], |row| Ok((row.get(0)?, row.get(1)?)));
    rows.expect("rows").map(|row| row.expect("a row")).collect()
}

/// How many rows each table holds for the account, with the account itself last.
fn owned(account: i64) -> Vec<i64> {
    let tables = [
        ("rating", "account"),
        ("meal", "account"),
        ("interaction", "account"),
        ("session", "account"),
        ("account", "id"),
    ];
    let count = |(table, key)| format!("SELECT '{table}', COUNT(*) FROM {table} WHERE {key} = ?1");
    let rows = rows(account, &tables.map(count).join(" UNION ALL "));
    rows.into_iter().map(|(_, rows)| rows).collect()
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(NONE)
    }

    /// The `name=value` pair of the session cookie this reply set.
    fn session(&self) -> String {
        let set = self.headers.get(header::SET_COOKIE);
        let set = set.expect("a session cookie").to_str().expect("ASCII");
        for guard in [
            "__Host-session=",
            "HttpOnly",
            "Secure",
            "SameSite=None",
            "Partitioned",
            "Path=/",
        ] {
            assert!(set.contains(guard), "{guard} is missing: {set}");
        }
        set.split(';').next().expect("name and value").to_owned()
    }
}

/// Somebody at the site, with the session cookie they hold, if any.
struct Visitor {
    cookie: String,
    address: Cow<'static, str>,
}

const GUEST: Visitor = Visitor {
    cookie: String::new(),
    address: Cow::Borrowed("192.0.2.1"),
};

impl Visitor {
    fn with(cookie: String) -> Self {
        Self { cookie, ..GUEST }
    }

    /// Sends one request; a null body sends no body at all.
    fn send(&self, method: &str, uri: &str, body: Value) -> Reply {
        let text = Some(&body).filter(|body| !body.is_null());
        self.send_text(method, uri, text.map(Value::to_string).unwrap_or_default())
    }

    fn send_text(&self, method: &str, uri: &str, body: String) -> Reply {
        self.ask("SITE", method, uri, body)
    }

    /// Sends one request to the Worker whose address the variable `worker` holds.
    fn ask(&self, worker: &str, method: &str, uri: &str, body: String) -> Reply {
        let request = Request::builder()
            .method(method)
            .uri(variable(worker) + uri)
            .header(header::COOKIE, &self.cookie)
            .header("visitor-address", &*self.address)
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .expect("request");
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .build()
            .new_agent();
        let mut response = agent.run(request).expect("an answer");
        Reply {
            status: response.status().as_u16(),
            headers: response.headers().clone(),
            text: response.body_mut().read_to_string().expect("text"),
        }
    }

    /// Sends the requests in order, each of which must answer `status`, and returns the last
    /// answer.
    fn gets<const N: usize>(&self, status: u16, asked: [(&str, &str, Value); N]) -> Value {
        let mut last = NONE;
        for (method, uri, body) in asked {
            let reply = self.send(method, uri, body);
            assert_eq!(reply.status, status, "{method} {uri}: {}", reply.text);
            last = reply.json();
        }
        last
    }

    fn read(&self, uri: &str) -> Value {
        self.gets(200, [("GET", uri, NONE)])
    }
}

/// A valid recommendation request with no pantry, limits or verdicts.
fn valid() -> Value {
    json!({
        "limits": [], "pantry": {}, "left": null, "max_minutes": null, "portion": 100.0,
        "weights": {"taste": 1.0, "nutrition": 1.0, "effort": 1.0, "pantry": 1.0, "novelty": 1.0},
        "verdicts": [], "critique": null
    })
}

/// 300 g of the catalogue dish `3`, eaten on the day given.
fn meal(day: &str) -> Value {
    json!({"day": day, "recipe": 3, "grams": 300.0})
}

fn stars(stars: u8) -> Value {
    json!({"stars": stars})
}

/// Preferences with one thing in the pantry and the first limit the assistant offers.
fn rice() -> Value {
    json!({"pantry": {"rice": "2026-12-14"}, "limits": [GUEST.read("/api/limits")[0]["name"]]})
}

fn length(list: &Value) -> usize {
    list.as_array().expect("a list").len()
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn the_open_routes_answer_a_guest() {
    let logged = || rows(0, "SELECT 'all', COUNT(*) FROM interaction WHERE ?1 = 0");
    let before = logged();
    let guest = GUEST;
    assert!(guest.read("/api/limits").is_array());
    assert!(guest.read("/api/defaults")["portion"].is_number());
    assert!(guest.read("/api/recipes?q=soup").is_array());

    let answer = guest.gets(200, [("POST", "/api/recommend", valid())]);
    assert_eq!(answer["source"], "none");
    let trace = guest.gets(200, [("POST", "/api/trace", valid())]);
    assert_eq!(length(&trace["stages"]), 4);
    // An empty pantry means every ingredient of each planned dish is still to buy.
    let plan = guest.gets(200, [("POST", "/api/plan", valid())]);
    assert_eq!(length(&plan["dishes"]), 3);
    assert!(length(&plan["shopping"]) > 0);

    assert_eq!(logged(), before, "a guest leaves no rows");
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn a_faulty_request_is_refused_with_its_reason() {
    let guest = GUEST;
    let missing = guest.gets(422, [("GET", "/api/recipes", NONE)]);
    assert!(
        missing["error"]
            .as_str()
            .is_some_and(|error| error.contains("q"))
    );
    let malformed = guest.send_text("POST", "/api/recommend", "{".to_owned());
    assert_eq!(malformed.status, 422, "{}", malformed.text);
    assert!(malformed.json()["error"].is_string());

    let mut unknown = valid();
    unknown["extra"] = json!(1);
    let mut negative = valid();
    negative["weights"]["taste"] = json!(-1.0);
    let cases = [
        ("/api/recommend", unknown, "unknown field"),
        ("/api/plan", negative, "taste"),
    ];
    for (uri, body, field) in cases {
        let reply = guest.send("POST", uri, body);
        assert_eq!(reply.status, 422, "{uri}: {}", reply.text);
        assert!(reply.text.contains(field), "{uri}: {}", reply.text);
    }

    let mut oversized = valid();
    oversized["pantry"] = json!({"x".repeat(BODY_LIMIT): 0});
    let oversized = ("POST", "/api/recommend", oversized);
    guest.gets(413, [oversized]);
}

#[test]
#[ignore = "needs the running Workers; use check-service"]
fn every_page_carries_the_headers_and_an_unknown_one_is_404() {
    let pages = ["/", "/supermarket", "/limits", "/account", "/missing"];
    let replies = pages.map(|page| GUEST.ask("PAGES", "GET", page, String::new()));
    assert_eq!(
        replies.each_ref().map(|reply| reply.status),
        [200, 200, 200, 200, 404]
    );
    for (page, Reply { headers, .. }) in pages.iter().zip(&replies) {
        assert_eq!(headers["x-content-type-options"], "nosniff", "{page}");
        assert_eq!(headers["referrer-policy"], "same-origin", "{page}");
        assert_eq!(headers["cache-control"], "private, no-store", "{page}");
        assert!(headers.contains_key("strict-transport-security"), "{page}");
        let policy = headers["content-security-policy"].to_str().expect("ASCII");
        assert!(policy.contains("script-src 'self'"), "{page}: {policy}");
        assert!(
            policy.contains("frame-ancestors https://qubut.github.io;"),
            "{page}: {policy}"
        );
        assert!(
            !policy.contains("script-src 'self' 'unsafe-inline'"),
            "{page}: {policy}"
        );
    }
    assert_eq!(GUEST.send("GET", "/api/nope", NONE).status, 404);
}

/// The cookies travel with requests from other sites, so the pages themselves must refuse a form
/// that another site sends.
#[test]
#[ignore = "needs the running Workers; use check-service"]
fn a_form_from_another_site_is_refused() {
    let post = |origin: &str| {
        let sent = ureq::post(variable("PAGES") + "/account")
            .config()
            .http_status_as_error(false)
            .build()
            .header(header::ORIGIN, origin)
            .send_form([("username", "sam")]);
        sent.expect("an answer").status().as_u16()
    };
    assert_eq!(post("https://example.com"), 403);
    assert_eq!(post(&variable("PAGES")), 200);
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn signup_login_and_logout_follow_the_session() {
    let alice = sign_up("sam");
    // Exactly these: neither the row number nor the password hash leaves the server.
    let profile = alice.read("/api/profile");
    let told = profile.as_object().expect("a profile").keys();
    assert!(
        told.eq(["meals", "preferences", "ratings", "username"]),
        "{profile}"
    );
    assert_eq!(profile["username"], "sam");
    alice.gets(204, [("POST", "/api/logout", NONE)]);
    alice.gets(401, [("GET", "/api/profile", NONE)]);

    let again = enter("/api/login", "SAM");
    assert_eq!(again.read("/api/profile")["username"], "sam");
    assert_ne!(again.cookie, alice.cookie, "login starts a new session");
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn wrong_password_and_unknown_name_get_the_same_refusal() {
    sign_up("wendy");
    let refusal = |username: &str| {
        let form = json!({"username": username, "key": key("not the password")});
        GUEST.gets(401, [("POST", "/api/login", form)])
    };
    assert_eq!(refusal("wendy"), refusal("nobody"));
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn a_taken_name_is_409_and_an_invalid_form_is_422() {
    sign_up("tess");
    let cases = [
        (409, "tess", OTHER_PASSWORD),
        (422, "ab", OTHER_PASSWORD),
        (422, "Tess", OTHER_PASSWORD),
        (422, "bad name", OTHER_PASSWORD),
    ];
    for (status, name, password) in cases {
        let form = json!({"username": name, "key": key(password)});
        let form = ("POST", "/api/signup", form);
        GUEST.gets(status, [form]);
    }
    // A password in place of the key never passes, so none reaches the server by mistake.
    let form = json!({"username": "carol", "key": PASSWORD});
    GUEST.gets(422, [("POST", "/api/signup", form)]);
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn guarded_routes_answer_401_without_a_session() {
    let change = json!({"old": key(PASSWORD), "new": key(OTHER_PASSWORD)});
    let asked = [
        ("GET", "/api/profile", NONE),
        ("PUT", "/api/preferences", rice()),
        ("PUT", "/api/ratings/3", stars(4)),
        ("DELETE", "/api/ratings/3", NONE),
        ("POST", "/api/meals", meal("2026-12-14")),
        ("DELETE", "/api/meals/abc", NONE),
        ("PUT", "/api/password", change),
        ("DELETE", "/api/account", json!({"key": key(PASSWORD)})),
    ];
    GUEST.gets(401, asked);
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn profile_keeps_preferences_ratings_and_meals() {
    let alice = sign_up("paula");
    let dish = &*DISH;
    let preferences = json!({
        "pantry": {"rice": "2026-12-14", "  tomato ": "2026-12-13"}, "limits": rice()["limits"], "portion": 250.0,
        "max_minutes": 30.0, "target_kcal": 2000.0,
        "weights": {"taste": 2.0, "nutrition": 1.0, "effort": 1.0, "pantry": 1.0, "novelty": 1.0}
    });
    let writes = [
        ("PUT", "/api/preferences", preferences),
        ("PUT", "/api/ratings/3", stars(4)),
        ("PUT", "/api/ratings/3", stars(5)),
    ];
    alice.gets(204, writes);
    let eaten = ("POST", "/api/meals", meal("2026-12-14"));
    let saved = alice.gets(200, [eaten]);
    assert_eq!(saved["recipe"], 3);
    assert_eq!(saved["name"], dish.name.as_str());
    // The nutrients are the catalogue's per 100 g, scaled to the grams eaten.
    assert_eq!(saved["grams"], 300.0);
    for (field, per_100) in [("kcal", dish.kcal), ("protein", dish.protein)] {
        let amount = saved[field].as_f64().expect("an amount");
        assert!((amount - f64::from(per_100) * 3.0).abs() < 1e-2, "{field}");
    }

    let profile = alice.read("/api/profile");
    let kept = &profile["preferences"];
    let pantry = json!({"rice": "2026-12-14", "tomato": "2026-12-13"});
    assert_eq!(kept["pantry"], pantry);
    assert_eq!(kept["portion"], 250.0);
    assert_eq!(kept["weights"]["taste"], 2.0);
    assert_eq!(length(&profile["ratings"]), 1);
    assert_eq!(profile["ratings"][0]["stars"], 5);
    assert_eq!(profile["ratings"][0]["name"], dish.name.as_str());
    assert_eq!(length(&profile["meals"]), 1);
    assert_eq!(profile["meals"][0]["day"], "2026-12-14");

    let meal = format!("/api/meals/{}", saved["id"].as_str().expect("meal id"));
    let removals = [("DELETE", &*meal, NONE), ("DELETE", "/api/ratings/3", NONE)];
    alice.gets(204, removals.clone());
    alice.gets(404, removals);
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn unknown_dishes_limits_and_dates_are_422() {
    let alice = sign_up("ursula");
    let unknown = json!({"day": "2026-12-14", "recipe": 4_000_000_000_u32, "grams": 100.0});
    let asked = [
        ("POST", "/api/meals", unknown),
        ("PUT", "/api/ratings/4000000000", stars(3)),
        ("POST", "/api/meals", meal("2026-99-99")),
    ];
    alice.gets(422, asked);
    let limit = json!({"pantry": {}, "limits": ["no such limit"]});
    let reply = alice.gets(422, [("PUT", "/api/preferences", limit)]);
    assert!(reply.to_string().contains("no such limit"), "{reply}");
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn each_logged_write_appends_one_interaction_row() {
    let alice = sign_up("ellen");
    let ellen = number("ellen");
    let counted =
        "SELECT kind, COUNT(*) FROM interaction WHERE account = ? GROUP BY kind ORDER BY kind";
    let row = |kind: &str, count| (kind.to_owned(), count);

    let answer = alice.gets(200, [("POST", "/api/recommend", valid())]);
    let shown = length(&answer["dishes"]) as i64;
    assert!(shown > 0, "the answer lists dishes: {answer}");
    assert_eq!(rows(ellen, counted), [row("shown", shown)]);

    let eaten = ("POST", "/api/meals", meal("2026-12-14"));
    let saved = alice.gets(200, [eaten]);
    let meal = format!("/api/meals/{}", saved["id"].as_str().expect("meal id"));
    let writes = [
        ("PUT", "/api/ratings/3", stars(4)),
        ("PUT", "/api/preferences", rice()),
        ("DELETE", &meal, NONE),
        ("PUT", "/api/ratings/3", stars(5)),
        ("DELETE", "/api/ratings/3", NONE),
    ];
    alice.gets(204, writes);
    let expected = [
        row("eaten", 1),
        row("rated", 2),
        row("shown", shown),
        row("uneaten", 1),
        row("unrated", 1),
    ];
    assert_eq!(rows(ellen, counted), expected);
    let given = "SELECT kind, CAST(value AS INTEGER) FROM interaction WHERE account = ? AND kind = 'rated' ORDER BY id";
    assert_eq!(rows(ellen, given), [row("rated", 4), row("rated", 5)]);
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn password_change_ends_old_sessions_and_replaces_the_password() {
    let alice = sign_up("petra");
    let wrong = json!({"old": key("not the password"), "new": key(OTHER_PASSWORD)});
    alice.gets(401, [("PUT", "/api/password", wrong)]);
    let change = json!({"old": key(PASSWORD), "new": key(OTHER_PASSWORD)});
    let changed = alice.send("PUT", "/api/password", change);
    assert_eq!(changed.status, 204, "{}", changed.text);
    let renewed = Visitor::with(changed.session());
    assert_ne!(renewed.cookie, alice.cookie, "the session id changes");
    alice.gets(401, [("GET", "/api/profile", NONE)]);
    renewed.read("/api/profile");

    for (status, password) in [(401, PASSWORD), (200, OTHER_PASSWORD)] {
        let login = json!({"username": "petra", "key": key(password)});
        let login = ("POST", "/api/login", login);
        GUEST.gets(status, [login]);
    }
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn account_deletion_leaves_no_rows_and_no_session_and_only_a_hash_was_stored() {
    let alice = sign_up("dora");
    let elsewhere = enter("/api/login", "dora");
    let writes = [
        ("PUT", "/api/preferences", rice()),
        ("PUT", "/api/ratings/3", stars(4)),
    ];
    alice.gets(204, writes);
    let asked = [
        ("POST", "/api/meals", meal("2026-12-14")),
        ("POST", "/api/recommend", valid()),
    ];
    alice.gets(200, asked);

    let dora = number("dora");
    // Neither the key nor the token is stored, only the SHA-256 of each.
    let stored = rows(dora, "SELECT key_hash, 0 FROM account WHERE id = ?");
    assert_eq!(stored, [(key(&key(PASSWORD)), 0)]);
    let (_, token) = alice.cookie.split_once('=').expect("name and value");
    let sessions = rows(dora, "SELECT token_hash, 0 FROM session WHERE account = ?");
    assert!(sessions.contains(&(key(token), 0)), "{sessions:?}");
    let pantry = "SELECT preferences ->> '$.pantry.rice', 0 FROM account WHERE id = ?";
    assert_eq!(rows(dora, pantry), [("2026-12-14".to_owned(), 0)]);
    let before = owned(dora);
    assert!(before.iter().all(|&rows| rows > 0), "{before:?}");

    let wrong = json!({"key": key("not the password")});
    alice.gets(401, [("DELETE", "/api/account", wrong)]);
    let right = json!({"key": key(PASSWORD)});
    alice.gets(204, [("DELETE", "/api/account", right)]);
    alice.gets(401, [("GET", "/api/profile", NONE)]);
    elsewhere.gets(401, [("GET", "/api/profile", NONE)]);
    assert_eq!(owned(dora), [0; 5]);
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn one_account_never_reads_or_changes_another_accounts_rows() {
    let alice = sign_up("alice");
    let bob = sign_up("bob");
    let writes = [
        ("PUT", "/api/preferences", rice()),
        ("PUT", "/api/ratings/3", stars(4)),
    ];
    alice.gets(204, writes);
    let eaten = ("POST", "/api/meals", meal("2026-12-14"));
    let saved = alice.gets(200, [eaten]);
    let hers = alice.read("/api/profile");
    assert_eq!(hers["preferences"]["pantry"], rice()["pantry"]);
    assert_eq!(hers["preferences"]["limits"], rice()["limits"]);
    assert_eq!(length(&hers["ratings"]), 1);
    assert_eq!(hers["ratings"][0]["stars"], 4);
    assert_eq!(length(&hers["meals"]), 1);
    assert_eq!(hers["meals"][0]["id"], saved["id"]);

    let his = bob.read("/api/profile");
    assert_eq!(length(&his["ratings"]), 0);
    assert_eq!(length(&his["meals"]), 0);
    assert_eq!(his["preferences"]["pantry"], json!({}));

    // Bob cannot delete Alice's rating or meal, and his own writes reach only his rows.
    let meal = format!("/api/meals/{}", saved["id"].as_str().expect("meal id"));
    let removals = [("DELETE", "/api/ratings/3", NONE), ("DELETE", &meal, NONE)];
    bob.gets(404, removals);
    let tomato = json!({"pantry": {"tomato": "2026-12-14"}, "limits": []});
    let writes = [
        ("PUT", "/api/ratings/3", stars(5)),
        ("PUT", "/api/preferences", tomato),
    ];
    bob.gets(204, writes);
    assert_eq!(alice.read("/api/profile"), hers);
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn a_session_ends_when_its_time_is_over() {
    let erin = sign_up("erin");
    erin.read("/api/profile");
    let over = "UPDATE session SET expires_at = unixepoch() WHERE account = ?";
    let changed = database().execute(over, [number("erin")]);
    assert_eq!(changed.expect("an update"), 1);
    erin.gets(401, [("GET", "/api/profile", NONE)]);
    enter("/api/login", "erin");
    assert_eq!(
        owned(number("erin")),
        [0, 0, 0, 1, 1],
        "the old one is gone"
    );
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn an_address_that_tries_too_often_is_refused_and_others_are_not() {
    // Within one IPv6 network every address belongs to the same connection.
    let networks: [fn(usize) -> String; 2] = [
        |_| "192.0.2.2".to_owned(),
        |n| format!("2001:db8:0:1::{n:x}"),
    ];
    for address in networks {
        assert!((0..210).any(|n| try_password(address(n), &format!("nobody-{n}")) == 429));
    }
    for other in ["192.0.2.3", "2001:db8:0:2::1"] {
        assert_eq!(try_password(other.to_owned(), "nobody"), 401);
    }
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn a_name_that_is_guessed_from_many_addresses_is_refused_and_others_are_not() {
    let guess = |n, name| try_password(format!("198.51.100.{n}"), name);
    // Capital letters name the same account.
    let names = ["victim", "Victim"].into_iter().cycle();
    assert!((0..50).zip(names).any(|(n, name)| guess(n, name) == 429));
    assert_eq!(guess(1, "bystander"), 401);
}

#[test]
#[ignore = "needs the running Worker; use check-service"]
fn an_address_that_floods_the_api_is_refused_and_others_are_not() {
    let flood = Visitor {
        address: "203.0.113.1".into(),
        ..GUEST
    };
    assert!((0..2500).any(|_| flood.send("GET", "/api/defaults", NONE).status == 429));
    GUEST.read("/api/defaults");
}

/// The status of a login with a wrong password.
fn try_password(address: String, username: &str) -> u16 {
    let form = json!({"username": username, "key": key(PASSWORD)});
    let visitor = Visitor {
        address: address.into(),
        ..GUEST
    };
    visitor.send("POST", "/api/login", form).status
}
