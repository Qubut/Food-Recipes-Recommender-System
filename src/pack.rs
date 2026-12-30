//! Builds the assistant from the prepared tables and the trained model, and keeps it as one file.
//! The Worker carries that file and reads nothing else.

use std::path::{Path, PathBuf};

use assistant::meals::Day;
use assistant::pipeline::Pipeline;
use assistant::{Assistant, FormatError};
use itertools::izip;
use polars::prelude::PolarsError;
use snafu::{ResultExt, Snafu, ensure};

use crate::data::{DataError, Tables};
use crate::models::baselines::Popular;
use crate::models::taste::Taste;
use crate::models::{ModelError, content, likes};
use crate::rules::{Rules, RulesError, rows};
use crate::settings::Settings;

/// Why there is no assistant to answer from. Where a command was left out, the message names it.
#[derive(Debug, Snafu)]
pub enum PackError {
    #[snafu(display("the prepared tables cannot be read; run `food-counsellor prepare` first"))]
    Prepared { source: DataError },
    #[snafu(display("{} is missing; run `food-counsellor train` first", path.display()))]
    ModelMissing { path: PathBuf },
    #[snafu(display("the prepared recipes and ratings are not as expected"))]
    Table { source: PolarsError },
    #[snafu(transparent)]
    Rules { source: RulesError },
    #[snafu(transparent)]
    Model { source: ModelError },
    #[snafu(display("cannot read {}; run `food-counsellor pack` first", path.display()))]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("cannot write {}", path.display()))]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("{} is of another version; run `food-counsellor pack` again", path.display()))]
    Format { path: PathBuf, source: FormatError },
}

/// The assistant for prepared tables and a trained model already in memory.
pub fn build(settings: &Settings, tables: &Tables, taste: &Taste) -> Result<Assistant, PackError> {
    let rules = Rules::load(&settings.knowledge)?;
    let catalogue = rows(&tables.recipes).and_then(|rows| rules.catalogue(rows));
    let catalogue = catalogue.context(TableSnafu)?;
    let dishes = catalogue.recipes.len();
    let popular = Popular::fit(&tables.ratings, dishes, &settings.methods.popular)?;
    let liked = izip!(0.., popular.scores()).filter(|(_, count)| **count > 0.0);
    let liked = liked.map(|(recipe, _)| recipe).collect();
    let enough = settings.knowledge.staple_share * dishes as f32;
    let common = catalogue.ingredients.iter();
    let common = common.filter(|ingredient| ingredient.dishes.len() as f32 >= enough);
    Ok(Assistant {
        config: settings.assistant.clone(),
        staples: common
            .map(|ingredient| (ingredient.name.clone(), rules.ingredient(&ingredient.name)))
            .collect(),
        pipeline: Pipeline {
            day: Day {
                defaults: settings.defaults,
                meals: settings.meals.clone(),
            },
            content: content::build(&tables.recipes)?,
            neutral: settings.methods.content.clone(),
            taste: taste.learned(liked, settings.methods.taste.history.get())?,
            config: settings.pipeline.clone(),
            catalogue,
        },
        likes: likes::build(&tables.ratings, dishes).context(TableSnafu)?,
        aliases: rules.aliases,
        unchecked: rules.unchecked,
    })
}

/// The assistant for the prepared tables and the trained model on disk. A missing file is an error
/// that names the command to run.
pub fn load(settings: &Settings) -> Result<Assistant, PackError> {
    let tables = Tables::load(settings).context(PreparedSnafu)?;
    let path = &settings.model.weights;
    ensure!(path.exists(), ModelMissingSnafu { path });
    let taste = &settings.methods.taste;
    let taste = taste.load(tables.recipes.height(), path)?;
    build(settings, &tables, &taste)
}

/// Writes the assistant where the Worker's build looks for it. The file only opens with the version
/// that wrote it.
pub fn save(assistant: &Assistant, path: &Path) -> Result<(), PackError> {
    let bytes = assistant.to_bytes().context(FormatSnafu { path })?;
    std::fs::write(path, bytes).context(WriteSnafu { path })
}

/// The assistant [`save`] wrote to `path`.
pub fn open(path: &Path) -> Result<Assistant, PackError> {
    let bytes = std::fs::read(path).context(ReadSnafu { path })?;
    Assistant::from_bytes(&bytes).context(FormatSnafu { path })
}
