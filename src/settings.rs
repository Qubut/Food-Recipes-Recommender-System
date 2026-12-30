//! The one place values come from. A key nobody reads is an error, so a misspelt
//! setting cannot silently leave an old value in force.

use std::path::{Path, PathBuf};

use assistant::AssistantConfig;
use assistant::api::Defaults;
use assistant::meals::Meals;
use assistant::pipeline::PipelineConfig;
use serde::Deserialize;
use snafu::{ResultExt, Snafu};

use crate::data::kind::KindConfig;
use crate::data::serving::ServingConfig;
use crate::eval::benchmark::BenchmarkConfig;
use crate::eval::evaluation::EvaluationConfig;
use crate::hub::HubConfig;
use crate::models::Methods;
use crate::models::matching::MatchingConfig;
use crate::rules::KnowledgeConfig;

/// Why no command can start: the settings file is missing or says something nobody reads.
#[derive(Debug, Snafu)]
pub enum SettingsError {
    #[snafu(display("cannot read settings {}", path.display()))]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("settings {} are invalid", path.display()))]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
}

/// The whole settings file, one field for each of its tables.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub hub: HubConfig,
    pub recipes: RecipeSource,
    pub crawl: CrawlSource,
    pub matching: MatchingConfig,
    pub prepared: Prepared,
    pub methods: Methods,
    pub evaluation: EvaluationConfig,
    pub serving: ServingConfig,
    pub benchmark: BenchmarkConfig,
    pub pipeline: PipelineConfig,
    pub model: Model,
    pub knowledge: KnowledgeConfig,
    pub assistant: AssistantConfig,
    /// What each meal of the day is made of.
    pub meals: Meals,
    pub kinds: KindConfig,
    /// Values a request page starts from.
    pub defaults: Defaults,
    /// The file that holds the whole assistant, ready to answer.
    pub packed: PathBuf,
}

/// Where the course recipes are and how their text columns are read.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeSource {
    pub path: PathBuf,
    pub slug: String,
    pub list_item: String,
}

/// The public rating crawl, which knows recipes by its own numbers.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrawlSource {
    pub recipes: PathBuf,
    pub ratings: PathBuf,
}

/// Cleaned tables every stage reads. Row numbers in them identify recipes, so both
/// files and any model trained on them belong together.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepared {
    pub recipes: PathBuf,
    pub ratings: PathBuf,
}

/// Where a trained model and the logs of its training are kept.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// Trained on the training period, for choosing settings.
    pub tuned: PathBuf,
    /// Trained on everything before the test period.
    pub weights: PathBuf,
    pub runs: PathBuf,
}

impl Settings {
    /// Loads and validates; nothing runs on partially valid settings.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        let text = std::fs::read_to_string(path).context(ReadSnafu { path })?;
        toml::from_str(&text).context(ParseSnafu { path })
    }
}
