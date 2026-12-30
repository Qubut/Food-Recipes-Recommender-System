//! Accounts and sessions. The browser derives a key from the password, slowly and salted with the
//! username, and sends only that key; a Worker may not spend the time a slow password hash needs.
//! The key is as hard to guess as the password was to stretch, so one SHA-256 of it is stored.

use axum::extract::{FromRef, FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum_extra::extract::CookieJar;
use axum_extra::extract::cookie::{Cookie, SameSite};
use chrono::Utc;
use cookie::time::Duration;
use nutype::nutype;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use snafu::OptionExt;
use utoipa::ToSchema;
use worker::query;

use crate::refusal::{Refusal, SignedOutSnafu};
use crate::store::Store;

/// The `__Host-` prefix makes a browser refuse the cookie unless it is secure and bound to this
/// host alone.
const COOKIE: &str = "__Host-session";
/// Seconds a session lasts after the login that started it: 30 days.
const SESSION: i64 = 30 * 24 * 60 * 60;

/// Login name: three to 32 lowercase ASCII letters, digits, dots, dashes or underscores.
#[nutype(
    validate(predicate = |name| (3..=32).contains(&name.len())
        && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'))),
    derive(Debug, Serialize, Deserialize),
    derive_unchecked(ToSchema)
)]
#[schema(min_length = 3, max_length = 32, pattern = "^[a-z0-9_.-]+$")]
pub struct Username(String);

/// What the browser derives from a password: 32 bytes as lowercase hexadecimal digits.
#[nutype(
    validate(predicate = |key| key.len() == 64
        && key.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))),
    derive(Deserialize),
    derive_unchecked(ToSchema)
)]
#[schema(min_length = 64, max_length = 64, pattern = "^[0-9a-f]+$")]
pub struct Key(String);

impl Key {
    fn hash(self) -> String {
        digest(self.into_inner())
    }
}

/// Sign-up form.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SignUp {
    pub username: Username,
    pub key: Key,
}

/// Login form. The name is not checked, so one that cannot exist is refused like an unknown one.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Login {
    pub username: String,
    pub key: Key,
}

/// Password change: the key of the current password and that of its replacement.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordChange {
    pub old: Key,
    pub new: Key,
}

/// Account deletion asks for the password again.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Deletion {
    pub key: Key,
}

/// A signed-in account, of which a client sees only the name.
///
/// Only a login, a sign-up or a valid session makes one, and every row is read or written for one,
/// so a route that forgets to ask for a session does not compile.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[schema(as = Me, description = "The account the session belongs to.")]
pub struct Account {
    #[serde(skip_serializing)]
    #[schema(ignore)]
    pub(crate) id: i64,
    pub(crate) username: String,
}

/// A handler that takes an account never sees an anonymous caller.
impl<S: Send + Sync> FromRequestParts<S> for Account
where
    Store: FromRef<S>,
{
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Refusal> {
        let jar = CookieJar::from_headers(&parts.headers);
        let token = jar.get(COOKIE).context(SignedOutSnafu)?.value();
        let account = Store::from_ref(state).signed_in(token).await?;
        account.context(SignedOutSnafu)
    }
}

/// A handler that takes an optional account gets `None` for an anonymous caller.
impl<S: Send + Sync> OptionalFromRequestParts<S> for Account
where
    Store: FromRef<S>,
{
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Option<Self>, Refusal> {
        match <Self as FromRequestParts<S>>::from_request_parts(parts, state).await {
            Err(Refusal::SignedOut) => Ok(None),
            account => account.map(Some),
        }
    }
}

impl Store {
    /// Creates an account. `None` means the name is already taken; the table enforces that a name
    /// is unique, so two sign-ups cannot both succeed.
    #[worker::send]
    pub async fn sign_up(&self, form: SignUp) -> worker::Result<Option<Account>> {
        let account = query!(
            &self.0,
            "INSERT INTO account (username, key_hash, created_at) VALUES (?, ?, ?)
             ON CONFLICT (username) DO NOTHING RETURNING id, username",
            &form.username,
            &form.key.hash(),
            &Utc::now(),
        )?;
        account.first(None).await
    }

    /// The account with this name and password. `None` does not say which of the two is wrong.
    #[worker::send]
    pub async fn log_in(&self, form: Login) -> worker::Result<Option<Account>> {
        let account = query!(
            &self.0,
            "SELECT id, username FROM account WHERE username = ? AND key_hash = ?",
            &form.username,
            &form.key.hash(),
        )?;
        account.first(None).await
    }

    /// Starts a session and returns the cookie that holds it. Sessions that ran out go first.
    #[worker::send]
    pub async fn sign_in(&self, account: &Account) -> worker::Result<Cookie<'static>> {
        let mut token = [0; 32];
        getrandom::fill(&mut token).map_err(|error| worker::Error::from(error.to_string()))?;
        let token = digest(token);
        let now = Utc::now().timestamp();
        let started = vec![
            query!(&self.0, "DELETE FROM session WHERE expires_at <= ?", &now)?,
            query!(
                &self.0,
                "INSERT INTO session (token_hash, account, expires_at) VALUES (?, ?, ?)",
                &digest(&token),
                &account.id,
                &(now + SESSION),
            )?,
        ];
        self.0.batch(started).await?;
        Ok(cookie(token, SESSION))
    }

    #[worker::send]
    async fn signed_in(&self, token: &str) -> worker::Result<Option<Account>> {
        let account = query!(
            &self.0,
            "SELECT id, username FROM session JOIN account ON account.id = session.account
             WHERE token_hash = ? AND expires_at > ?",
            &digest(token),
            &Utc::now().timestamp(),
        )?;
        account.first(None).await
    }

    /// Ends the session a caller's cookie names and returns the cookie that replaces it.
    #[worker::send]
    pub async fn sign_out(&self, jar: &CookieJar) -> worker::Result<Cookie<'static>> {
        let token = jar.get(COOKIE).map_or("", |cookie| cookie.value());
        let ended = query!(
            &self.0,
            "DELETE FROM session WHERE token_hash = ?",
            &digest(token)
        )?;
        ended.run().await?;
        Ok(cookie(String::new(), 0))
    }

    /// Replaces the password and ends every session of the account. Returns `false` and changes
    /// nothing when the old password is wrong.
    #[worker::send]
    pub async fn change_password(
        &self,
        account: &Account,
        form: PasswordChange,
    ) -> worker::Result<bool> {
        let changed = query!(
            &self.0,
            "UPDATE account SET key_hash = ? WHERE id = ? AND key_hash = ? RETURNING id",
            &form.new.hash(),
            &account.id,
            &form.old.hash(),
        )?;
        Ok(changed.first::<i64>(Some("id")).await?.is_some())
    }

    /// Deletes the account with everything it stored, its sessions included. Returns `false` and
    /// deletes nothing when the password is wrong.
    #[worker::send]
    pub async fn delete(&self, account: &Account, form: Deletion) -> worker::Result<bool> {
        let deleted = query!(
            &self.0,
            "DELETE FROM account WHERE id = ? AND key_hash = ? RETURNING id",
            &account.id,
            &form.key.hash(),
        )?;
        Ok(deleted.first::<i64>(Some("id")).await?.is_some())
    }
}

fn digest(secret: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(secret))
}

/// The session cookie: out of reach of scripts, and sent over HTTPS or to this machine only. The
/// pages also run in a frame on another site, so the browser keeps one cookie for each site they are
/// opened on. The pages refuse a form another site sends. With zero seconds the browser drops it.
fn cookie(token: String, seconds: i64) -> Cookie<'static> {
    Cookie::build((COOKIE, token))
        .path("/")
        .http_only(true)
        .secure(true)
        .same_site(SameSite::None)
        .partitioned(true)
        .max_age(Duration::seconds(seconds))
        .build()
}
