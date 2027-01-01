//! Every way a request can fail, with its status and its sentence, so a handler only says what
//! succeeds.

use assistant::api::Problem;
use assistant::catalogue::UnknownDish;
use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use snafu::Snafu;
use utoipa::IntoResponses;

const FAILED: &str = "The assistant could not answer. The failure was logged on the server.";

/// Why a request is not answered. The text of a person's own mistake is shown to them; any other
/// is logged and answered with a general sentence, so no internal detail leaves the server.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(crate)))]
pub enum Refusal {
    #[snafu(transparent)]
    UnknownDish { source: UnknownDish },
    #[snafu(transparent)]
    Platform { source: worker::Error },
    #[snafu(context(false), display("{}", source.body_text()))]
    Body { source: JsonRejection },
    #[snafu(context(false), display("{}", source.body_text()))]
    Query { source: QueryRejection },
    #[snafu(display("Log in first."))]
    SignedOut,
    #[snafu(display("Wrong username or password."))]
    WrongLogin,
    #[snafu(display("The password is wrong."))]
    WrongPassword,
    #[snafu(display("That name is taken."))]
    NameTaken,
    #[snafu(display("Too many tries. Wait a minute."))]
    TooManyTries,
    #[snafu(display("There is no {what}."))]
    Absent { what: &'static str },
}

/// The answer to a request that is refused.
#[derive(Serialize, IntoResponses)]
#[response(status = "default")]
pub struct Refused(Problem);

impl Refusal {
    fn status(&self) -> StatusCode {
        match self {
            Self::SignedOut | Self::WrongLogin | Self::WrongPassword => StatusCode::UNAUTHORIZED,
            Self::NameTaken => StatusCode::CONFLICT,
            Self::TooManyTries => StatusCode::TOO_MANY_REQUESTS,
            Self::Absent { .. } => StatusCode::NOT_FOUND,
            Self::Body { source } if source.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                StatusCode::PAYLOAD_TOO_LARGE
            }
            Self::Body { .. } | Self::Query { .. } | Self::UnknownDish { .. } => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            Self::Platform { .. } => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// The sentence the caller gets.
    fn told(&self) -> String {
        match self {
            Self::Platform { .. } => FAILED.to_owned(),
            mistake => mistake.to_string(),
        }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        if let Self::Platform { source } = &self {
            worker::console_error!("{source}");
        }
        let error = self.told();
        (self.status(), Json(Refused(Problem { error }))).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_is_told_and_a_failure_hides_its_detail() {
        let mistake = Refusal::from(UnknownDish { recipe: 7 });
        assert_eq!(mistake.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(mistake.told(), "there is no dish number 7");
        let failure = Refusal::from(worker::Error::from("no such table: account"));
        assert_eq!(failure.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(failure.told(), FAILED);
    }
}
