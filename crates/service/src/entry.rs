//! What only runs on Cloudflare: the assistant inside the Worker's own file, the limits around the
//! routes, and the two events that start the Worker and hand it a request.

use std::sync::{Arc, LazyLock};

use assistant::Assistant;
use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::HeaderValue;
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

/// Refuses an address that tried passwords too often within the last minute.
async fn limited(
    State(attempts): State<Arc<RateLimiter>>,
    request: Request,
    next: Next,
) -> Result<Response, Refusal> {
    let address = request.headers().get("cf-connecting-ip");
    let address = address.map_or(&b""[..], HeaderValue::as_bytes);
    let address = String::from_utf8_lossy(address).into_owned();
    ensure!(attempts.limit(address).await?.success, TooManyTriesSnafu);
    Ok(next.run(request).await)
}

#[event(fetch)]
async fn fetch(
    request: HttpRequest,
    env: Env,
    _: Context,
) -> worker::Result<axum::http::Response<Body>> {
    let attempts = Arc::new(env.rate_limiter("ATTEMPTS")?);
    let app = App {
        assistant: &ASSISTANT,
        store: Store(Arc::new(env.d1("DB")?)),
    };
    let guarded = guarded().route_layer(from_fn_with_state(attempts, limited));
    let mut router = Router::from(open().merge(guarded))
        .with_state(app)
        .layer(DefaultBodyLimit::max(BODY_LIMIT));
    Ok(router.call(request).await?)
}
