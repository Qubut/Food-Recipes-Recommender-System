//! What can be learned or counted from recipes and ratings. The assistant ranks with these
//! models and the evaluation compares them, so neither owns them.

pub mod baselines;
pub mod content;
pub mod likes;
pub mod matching;
pub mod sparse;
pub mod taste;

use std::path::PathBuf;

use assistant::catalogue::UnknownDish;
use assistant::content::ContentConfig;
use polars::prelude::PolarsError;
use serde::Deserialize;
use snafu::Snafu;

use self::baselines::{ItemKnnConfig, PopularConfig};
use self::taste::TasteConfig;

/// Why a model cannot be built, trained, stored or asked.
#[derive(Debug, Snafu)]
pub enum ModelError {
    #[snafu(transparent)]
    Table { source: PolarsError },
    #[snafu(display("matrix column {column} holds a null"))]
    Null { column: &'static str },
    #[snafu(display(
        "entry ({row}, {col}) lies outside the matrix of {rows} rows and {cols} columns"
    ))]
    OutOfRange {
        row: u32,
        col: u32,
        rows: usize,
        cols: usize,
    },
    #[snafu(transparent)]
    UnknownDish { source: UnknownDish },
    #[snafu(display("training stopped: {message}"))]
    Training { message: String },
    #[snafu(display("cannot read or write the model {}", path.display()))]
    Record {
        path: PathBuf,
        source: burn::store::RecordError,
    },
    #[snafu(display("cannot load the embedding model"))]
    Embedder { source: minilm_burn::LoadError },
    #[snafu(display("cannot read the scores back"))]
    Readback { source: burn::tensor::DataError },
}

/// Settings of every model, shared so that the live ranking uses what the evaluation judged.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Methods {
    pub taste: TasteConfig,
    pub content: ContentConfig,
    pub popular: PopularConfig,
    pub item_knn: ItemKnnConfig,
}
