//! The JSON API of the assistant and its accounts, as one Cloudflare Worker.
//!
//! The Worker carries the packed assistant inside its own file and keeps accounts in a D1
//! database. It has no address of its own: only the Worker that draws the pages can call it.
//! Natively the crate builds only the routes, which is enough to write their OpenAPI document.

mod accounts;
#[cfg(target_family = "wasm")]
mod entry;
mod refusal;
mod store;

use std::sync::Arc;

use assistant::Assistant;
use assistant::api::{Answer, Defaults, Found, LimitView, Plan, Problem, Trace};
use assistant::domain::{Request, Stars};
use axum::extract::{FromRef, FromRequest, FromRequestParts, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};
use snafu::{OptionExt, ensure};
use utoipa::{IntoParams, OpenApi, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};
use worker::RateLimiter;

use crate::accounts::{Account, Deletion, Login, PasswordChange, SignUp};
use crate::refusal::{
    AbsentSnafu, NameTakenSnafu, Refusal, TooManyTriesSnafu, WrongLoginSnafu, WrongPasswordSnafu,
};
use crate::store::{Meal, MealInput, Preferences, Profile, Store};

/// A JSON body, in either direction. One that cannot be read is refused with its reason.
#[derive(FromRequest)]
#[from_request(via(axum::Json), rejection(Refusal))]
struct Json<T>(T);

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

#[derive(FromRequestParts)]
#[from_request(via(axum::extract::Query), rejection(Refusal))]
struct Query<T>(T);

type Answered<T> = Result<Json<T>, Refusal>;
type Done = Result<StatusCode, Refusal>;

/// What the routes answer from.
#[derive(Clone, FromRef)]
struct App {
    assistant: &'static Assistant,
    store: Store,
    /// Counts the logins tried on each name, whichever address they come from.
    guesses: Arc<RateLimiter>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct Search {
    q: String,
}

/// A rating of one dish on the five-star scale. The dish is named by the path.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct RatingInput {
    stars: Stars,
}

/// The diets and allergies a person can choose, with what each forbids.
#[utoipa::path(get, path = "/api/limits",responses((status = 200, body = Vec<LimitView>)))]
async fn limits(State(assistant): State<&'static Assistant>) -> Json<Vec<LimitView>> {
    Json(assistant.limits())
}

/// What a page starts from until the person sets values of their own.
#[utoipa::path(get, path = "/api/defaults",responses((status = 200, body = Defaults)))]
async fn defaults(State(assistant): State<&'static Assistant>) -> Json<Defaults> {
    Json(assistant.defaults())
}

/// Finds dishes by the words of their names, so a meal that was never suggested can be logged too.
#[utoipa::path(get, path = "/api/recipes",params(Search), responses((status = 200, body = Vec<Found>), (status = "default", body = Problem)))]
async fn recipes(
    State(assistant): State<&'static Assistant>,
    Query(search): Query<Search>,
) -> Json<Vec<Found>> {
    Json(assistant.find(&search.q))
}

/// Answers a request. A signed-in person's answer is also logged, one `shown` row per dish
/// with its rank.
#[utoipa::path(post, path = "/api/recommend", responses((status = 200, body = Answer), (status = "default", body = Problem)))]
async fn recommend(
    State(app): State<App>,
    account: Option<Account>,
    Json(request): Json<Request>,
) -> Answered<Answer> {
    let answer = app.assistant.answer(&request)?;
    if let Some(account) = account {
        app.store.record_shown(&account, &answer.dishes).await?;
    }
    Ok(Json(answer))
}

/// Dishes for the coming days that share what they need, and the shopping list for them.
#[utoipa::path(post, path = "/api/plan",responses((status = 200, body = Plan), (status = "default", body = Problem)))]
async fn plan(
    State(assistant): State<&'static Assistant>,
    Json(request): Json<Request>,
) -> Answered<Plan> {
    Ok(Json(assistant.plan(&request)?))
}

/// How the same request is decided: the dishes each stage leaves and what each rule removes.
#[utoipa::path(post, path = "/api/trace",responses((status = 200, body = Trace), (status = "default", body = Problem)))]
async fn trace(
    State(assistant): State<&'static Assistant>,
    Json(request): Json<Request>,
) -> Answered<Trace> {
    Ok(Json(assistant.trace(&request)?))
}

/// Creates an account and logs it in. A taken name answers 409: usernames are public handles,
/// so revealing that a name is taken is accepted.
#[utoipa::path(post, path = "/api/signup", responses((status = 200, body = Account), (status = "default", body = Problem)))]
async fn signup(
    State(store): State<Store>,
    jar: CookieJar,
    Json(form): Json<SignUp>,
) -> Result<(CookieJar, Json<Account>), Refusal> {
    let account = store.sign_up(form).await?.context(NameTakenSnafu)?;
    Ok((jar.add(store.sign_in(&account).await?), Json(account)))
}

/// Starts a session. The refusal does not say whether the name or the password was wrong.
#[utoipa::path(post, path = "/api/login",responses((status = 200, body = Account), (status = "default", body = Problem)))]
async fn login(
    State(App { store, guesses, .. }): State<App>,
    jar: CookieJar,
    Json(form): Json<Login>,
) -> Result<(CookieJar, Json<Account>), Refusal> {
    let tried = guesses.limit(form.username.to_ascii_lowercase()).await?;
    ensure!(tried.success, TooManyTriesSnafu);
    let account = store.log_in(form).await?.context(WrongLoginSnafu)?;
    Ok((jar.add(store.sign_in(&account).await?), Json(account)))
}

/// Ends the caller's session. A caller without one gets the same answer.
#[utoipa::path(post, path = "/api/logout",responses((status = 204), (status = "default", body = Problem)))]
async fn logout(
    State(store): State<Store>,
    jar: CookieJar,
) -> Result<(CookieJar, StatusCode), Refusal> {
    let ended = store.sign_out(&jar).await?;
    Ok((jar.add(ended), StatusCode::NO_CONTENT))
}

/// Everything the account stored: preferences, ratings and meals. Without a session the answer is
/// 401, as on every route that reads or writes for an account.
#[utoipa::path(get, path = "/api/profile", responses((status = 200, body = Profile), (status = "default", body = Problem)))]
async fn profile(State(store): State<Store>, account: Account) -> Answered<Profile> {
    Ok(Json(store.profile(&account).await?))
}

/// Replaces every saved preference, pantry and limits included.
#[utoipa::path(put, path = "/api/preferences", responses((status = 204), (status = "default", body = Problem)))]
async fn set_preferences(
    State(store): State<Store>,
    account: Account,
    Json(preferences): Json<Preferences>,
) -> Done {
    store.set_preferences(&account, &preferences).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sets the rating of the dish; a second rating replaces the first.
#[utoipa::path(put, path = "/api/ratings/{recipe}", responses((status = 204), (status = "default", body = Problem)))]
async fn rate(
    State(app): State<App>,
    account: Account,
    Path(recipe): Path<u32>,
    Json(input): Json<RatingInput>,
) -> Done {
    let dish = app.assistant.catalogue_entry(recipe)?;
    app.store.rate(&account, &dish, input.stars).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes the rating back, so the dish no longer says anything about the person's taste. One that
/// was never rated answers 404.
#[utoipa::path(delete, path = "/api/ratings/{recipe}",responses((status = 204), (status = "default", body = Problem)))]
async fn unrate(State(store): State<Store>, account: Account, Path(recipe): Path<u32>) -> Done {
    let what = "rating of that dish";
    ensure!(store.unrate(&account, recipe).await?, AbsentSnafu { what });
    Ok(StatusCode::NO_CONTENT)
}

/// Logs one meal for its day. The nutrients come from the catalogue, never from the caller.
#[utoipa::path(post, path = "/api/meals", responses((status = 200, body = Meal), (status = "default", body = Problem)))]
async fn log_meal(
    State(app): State<App>,
    account: Account,
    Json(meal): Json<MealInput>,
) -> Answered<Meal> {
    let dish = app.assistant.catalogue_entry(meal.recipe)?;
    Ok(Json(app.store.log_meal(&account, &dish, meal).await?))
}

/// Removes a meal that was logged by mistake. Another person's meal answers 404, like one that
/// does not exist.
#[utoipa::path(delete, path = "/api/meals/{id}",responses((status = 204), (status = "default", body = Problem)))]
async fn unlog_meal(State(store): State<Store>, account: Account, Path(id): Path<String>) -> Done {
    let what = "such meal";
    ensure!(store.unlog_meal(&account, &id).await?, AbsentSnafu { what });
    Ok(StatusCode::NO_CONTENT)
}

/// Replaces the password. Other sessions of the account end, and this one gets a new cookie.
#[utoipa::path(put, path = "/api/password", responses((status = 204), (status = "default", body = Problem)))]
async fn change_password(
    State(store): State<Store>,
    account: Account,
    jar: CookieJar,
    Json(form): Json<PasswordChange>,
) -> Result<(CookieJar, StatusCode), Refusal> {
    ensure!(
        store.change_password(&account, form).await?,
        WrongPasswordSnafu
    );
    let started = store.sign_in(&account).await?;
    Ok((jar.add(started), StatusCode::NO_CONTENT))
}

/// Deletes the account with everything it stored, every session included.
#[utoipa::path(delete, path = "/api/account", responses((status = 204), (status = "default", body = Problem)))]
async fn delete_account(
    State(store): State<Store>,
    account: Account,
    Json(form): Json<Deletion>,
) -> Done {
    ensure!(store.delete(&account, form).await?, WrongPasswordSnafu);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(OpenApi)]
#[openapi(info(title = "Food counselling assistant", version = "0.1.0"))]
struct Api;

/// The routes that need no password.
fn open() -> OpenApiRouter<App> {
    OpenApiRouter::with_openapi(Api::openapi())
        .routes(routes!(limits))
        .routes(routes!(defaults))
        .routes(routes!(recipes))
        .routes(routes!(recommend))
        .routes(routes!(plan))
        .routes(routes!(trace))
        .routes(routes!(logout))
        .routes(routes!(profile))
        .routes(routes!(set_preferences))
        .routes(routes!(rate, unrate))
        .routes(routes!(log_meal))
        .routes(routes!(unlog_meal))
}

/// The routes that check or set a password.
fn guarded() -> OpenApiRouter<App> {
    OpenApiRouter::new()
        .routes(routes!(signup))
        .routes(routes!(login))
        .routes(routes!(change_password))
        .routes(routes!(delete_account))
}

/// The OpenAPI document of the routes, generated from the declarations that serve them.
pub fn document() -> utoipa::openapi::OpenApi {
    open().merge(guarded()).into_openapi()
}

#[cfg(test)]
mod tests {
    #[test]
    fn openapi_document_equals_the_published_one() {
        let published = include_str!("../../../site/openapi.json");
        let document = super::document().to_pretty_json().unwrap();
        assert_eq!(document.trim(), published.trim());
    }
}
