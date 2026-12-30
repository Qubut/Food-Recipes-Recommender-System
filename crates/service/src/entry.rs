//! What only runs on Cloudflare: the assistant inside the Worker's own file, the limits around the
//! routes, and the two events that start the Worker and hand it a request.

use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, LazyLock};

use assistant::Assistant;
use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::Response;
use snafu::ensure;
use tower_service::Service;
use worker::{Context, Env, HttpRequest, RateLimiter, event};

use crate::refusal::{Refusal, TooManyTriesSnafu};
use crate::store::Store;
use crate::{App, guarded, open};

/// Largest accepted request body, in bytes.
const BODY_LIMIT: usize = 64 * 1024;

static ASSISTANT: LazyLock<Assistant> = LazyLock::new(|| {
    let packed = include_bytes!("../../../artifacts/assistant.bin");
    Assistant::from_bytes(packed).expect("the packed assistant is of this version")
});

/// Loads the assistant before the first request, whose time is limited far more tightly.
#[event(start)]
fn start() {
    LazyLock::force(&ASSISTANT);
}

/// Refuses a visitor who asked too often within the last minute.
///
/// One IPv6 connection owns a whole /64 network and could take a new address for every request, so
/// the network counts as the visitor.
async fn limited(
    State(limiter): State<Arc<RateLimiter>>,
    request: Request,
    next: Next,
) -> Result<Response, Refusal> {
    let address = request.headers().get("visitor-address");
    let address = address.and_then(|address| address.to_str().ok()?.parse().ok());
    let visitor = match address.as_ref().map(IpAddr::to_canonical) {
        Some(IpAddr::V6(address)) => Ipv6Addr::from(u128::from(address) >> 64 << 64).to_string(),
        Some(address) => address.to_string(),
        None => String::new(),
    };
    ensure!(limiter.limit(visitor).await?.success, TooManyTriesSnafu);
    Ok(next.run(request).await)
}

#[event(fetch)]
async fn fetch(
    request: HttpRequest,
    env: Env,
    _: Context,
) -> worker::Result<axum::http::Response<Body>> {
    let [calls, attempts, guesses] =
        ["CALLS", "ATTEMPTS", "GUESSES"].map(|name| env.rate_limiter(name).map(Arc::new));
    let app = App {
        assistant: &ASSISTANT,
        store: Store(Arc::new(env.d1("DB")?)),
        guesses: guesses?,
    };
    let guarded = guarded().route_layer(from_fn_with_state(attempts?, limited));
    let mut router = Router::from(open().merge(guarded))
        .with_state(app)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(from_fn_with_state(calls?, limited));
    Ok(router.call(request).await?)
}
