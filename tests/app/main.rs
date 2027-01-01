//! The tests of the app, in one program because every program links the whole numerics stack.

mod answers;
mod baselines;
mod content;
mod data;
mod evaluation;
mod fixture;
mod pantry;
mod rules;
mod taste;

use std::path::Path;
use std::sync::LazyLock;

use assistant::Assistant;
use assistant::domain::{Request, Stars, Verdict};
use food_counsellor::data::Tables;
use food_counsellor::settings::Settings;
use itertools::Itertools;
use polars::prelude::{DataFrame, DataType, IntoLazy, col, df};
use serde_json::{Value, json};

/// The settings the app runs with.
static SETTINGS: LazyLock<Settings> =
    LazyLock::new(|| Settings::load(Path::new("settings.toml")).unwrap());

/// An assistant over the recipes of the tests, with its settings and tables.
static FIXTURE: LazyLock<(Settings, Assistant, Tables)> = LazyLock::new(|| {
    let dir = tempfile::tempdir().unwrap();
    let settings = fixture::settings(&dir);
    let (assistant, tables) = fixture::assistant(&settings, &dir);
    (settings, assistant, tables)
});

/// Ratings from rows of a person, a dish, its stars and the day.
fn ratings(rows: impl IntoIterator<Item = (u64, u32, u8, i32)>) -> DataFrame {
    let (user, recipe, stars, date): (Vec<_>, Vec<_>, Vec<_>, Vec<_>) =
        rows.into_iter().multiunzip();
    df!["user" => user, "recipe" => recipe, "stars" => stars, "date" => date]
        .unwrap()
        .lazy()
        .with_column(col("date").cast(DataType::Date))
        .collect()
        .unwrap()
}

fn verdicts(ratings: &[(u32, u8)]) -> Vec<Verdict> {
    let verdict = |&(recipe, stars)| Verdict {
        recipe,
        stars: Stars::try_new(stars).unwrap(),
    };
    ratings.iter().map(verdict).collect()
}

/// A request with every weight at `weight` and the fields of `extra`.
fn request(weight: f32, extra: Value) -> Request {
    let weights = ["taste", "nutrition", "effort", "pantry", "novelty"];
    let weights: serde_json::Map<_, _> = weights
        .map(|name| (name.to_owned(), json!(weight)))
        .into_iter()
        .collect();
    let mut request = json!({ "weights": weights });
    let fields = request.as_object_mut().unwrap();
    fields.extend(extra.as_object().cloned().unwrap());
    serde_json::from_value(request).unwrap()
}
