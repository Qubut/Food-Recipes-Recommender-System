//! Turns the recipes handed out in the course and the public rating crawl into two clean tables.
//!
//! The sources share no key, so a table says which crawled recipe is which course recipe. A crawled
//! recipe outside it is left out with its ratings, because giving a rating to the wrong dish is
//! worse than losing it.

pub mod courses;
pub mod kind;
pub mod serving;

use std::path::{Path, PathBuf};

use polars::prelude::{
    ClosedInterval, DataFrame, DataType, Engine, Expr, IntoLazy, LazyCsvReader, LazyFileListReader,
    LazyFrame, ParquetWriter, PlRefPath, PolarsError, PolarsResult, StrptimeOptions,
    all_horizontal, col, cols, element, lit,
};
use snafu::{ResultExt, Snafu, ensure};

use crate::models::ModelError;
use crate::settings::Settings;

/// Why the raw files give no clean tables.
#[derive(Debug, Snafu)]
pub enum DataError {
    #[snafu(display("cannot build the {table} table"))]
    Table {
        table: &'static str,
        source: PolarsError,
    },
    #[snafu(transparent)]
    Model { source: ModelError },
    #[snafu(display("no recipe has a measured serving, so no other recipe can take one"))]
    NoneMeasured,
    #[snafu(display("no recipe has a category of the portal, so no kind of dish can be learned"))]
    NoneLabelled,
    #[snafu(display("{rows} rows of the {table} table break: {rule}"))]
    Invalid {
        table: &'static str,
        rule: &'static str,
        rows: usize,
    },
    #[snafu(display("cannot write {}", path.display()))]
    Create {
        path: PathBuf,
        source: std::io::Error,
    },
}

const RECIPES: &str = "recipes";
const RATINGS: &str = "ratings";

/// Both tables, checked. Row `recipe` of one is column `recipe` of the other.
#[derive(Debug, Clone)]
pub struct Tables {
    pub recipes: DataFrame,
    pub ratings: DataFrame,
}

impl Tables {
    /// Builds both tables from the raw sources. Any row that breaks a rule fails the
    /// build: a dish without its full ingredient list would pass every hard limit.
    pub fn build(settings: &Settings) -> Result<Self, DataError> {
        let recipes = recipes(settings)
            .and_then(LazyFrame::collect)
            .context(TableSnafu { table: RECIPES })?;
        let recipes = serving::attach(settings, recipes)?;
        let recipes = kind::attach(settings, recipes)?;
        check(
            RECIPES,
            &recipes,
            [
                ("the slug is known", col("slug").is_not_null()),
                (
                    "the ingredient list has the announced length",
                    col("ingredients").list().len().eq(col("ingredient_count")),
                ),
                (
                    "nutrition is finite and not negative",
                    all_horizontal([cols(NUTRITION)
                        .as_expr()
                        .is_finite()
                        .and(cols(NUTRITION).as_expr().gt_eq(0))])
                    .context(TableSnafu { table: RECIPES })?,
                ),
                (
                    "a known duration is positive",
                    col("minutes").is_null().or(col("minutes").gt(0)),
                ),
                (
                    "every serving is a positive weight",
                    col("serving").gt(0.0).fill_null(lit(false)),
                ),
            ],
        )?;

        let ratings = ratings(settings, &recipes)
            .and_then(|table| table.collect_with_engine(Engine::Streaming))
            .map(|result| result.unwrap_single())
            .context(TableSnafu { table: RATINGS })?;
        check(
            RATINGS,
            &ratings,
            [(
                "stars are between one and five",
                col("stars").is_between(1, 5, ClosedInterval::Both),
            )],
        )?;
        Ok(Self { recipes, ratings })
    }

    /// Writes both tables for the other commands.
    pub fn save(&mut self, settings: &Settings) -> Result<(), DataError> {
        save(RECIPES, &mut self.recipes, &settings.prepared.recipes)?;
        save(RATINGS, &mut self.ratings, &settings.prepared.ratings)
    }

    /// Reads tables written by [`Tables::save`].
    pub fn load(settings: &Settings) -> Result<Self, DataError> {
        let read = |table, path| {
            parquet(path)
                .and_then(LazyFrame::collect)
                .context(TableSnafu { table })
        };
        Ok(Self {
            recipes: read(RECIPES, &settings.prepared.recipes)?,
            ratings: read(RATINGS, &settings.prepared.ratings)?,
        })
    }
}

/// The parquet table at `path`.
pub(crate) fn parquet(path: &Path) -> PolarsResult<LazyFrame> {
    LazyFrame::scan_parquet(path_ref(path), Default::default())
}

/// Writes `frame` as the parquet table at `path`.
fn save(table: &'static str, frame: &mut DataFrame, path: &Path) -> Result<(), DataError> {
    let file = std::fs::File::create(path).context(CreateSnafu { path })?;
    let written = ParquetWriter::new(file).finish(frame);
    written.map(drop).context(TableSnafu { table })
}

/// The table at `path`, whose first row names the columns.
pub(crate) fn csv(path: &Path) -> PolarsResult<LazyFrame> {
    LazyCsvReader::new(path_ref(path)).finish()
}

/// The crawl's recipes by the `slug` of the course recipe each of them is.
fn crawled(settings: &Settings) -> PolarsResult<LazyFrame> {
    let matches = csv(&settings.matching.table)?;
    Ok(csv(&settings.crawl.recipes)?.inner_join(matches, col("recipe_id"), col("recipe_id")))
}

/// Finds the course recipe that each crawled recipe is, for the table that [`Tables::build`] joins by.
pub fn matches(settings: &Settings) -> Result<DataFrame, DataError> {
    let table = TableSnafu { table: "matches" };
    let crawl = csv(&settings.crawl.recipes).and_then(|crawl| {
        let texts = [
            col("recipe_name").alias("name"),
            col("recipe_directions").alias("directions"),
        ];
        crawl.with_columns(texts).collect()
    });
    let known = recipes(settings).and_then(LazyFrame::collect);
    let found = settings
        .matching
        .matches(&crawl.context(table)?, &known.context(table)?)?;
    Ok(found)
}

/// Columns given per 100 g of the finished dish.
pub const NUTRITION: [&str; 4] = ["kcal", "protein", "carbohydrates", "fat"];

fn path_ref(path: &Path) -> PlRefPath {
    PlRefPath::new(path.to_string_lossy())
}

fn recipes(settings: &Settings) -> PolarsResult<LazyFrame> {
    let source = &settings.recipes;
    let item = element();
    LazyCsvReader::new(path_ref(&source.path))
        .with_infer_schema_length(None)
        .finish()
        .map(|raw| {
            raw.select([
                col("recipe_id")
                    .str()
                    .extract(lit(source.slug.as_str()), 1)
                    .str()
                    .to_lowercase()
                    .alias("slug"),
                col("recipe_name").alias("name"),
                cols(NUTRITION).as_expr().strict_cast(DataType::Float32),
                col("duration")
                    .strict_cast(DataType::Float32)
                    .alias("minutes"),
                col("preperation_steps")
                    .strict_cast(DataType::UInt32)
                    .alias("steps"),
                col("ingredients")
                    .strict_cast(DataType::UInt32)
                    .alias("ingredient_count"),
                col("ingredients_list")
                    .str()
                    .extract_all(lit(source.list_item.as_str()))
                    .list()
                    .eval(
                        item.clone()
                            .str()
                            .slice(lit(1), item.str().len_chars() - lit(2)),
                    )
                    .alias("ingredients"),
                col("recipe_directions").alias("directions"),
            ])
            .with_row_index("recipe", None)
        })
}

fn ratings(settings: &Settings, recipes: &DataFrame) -> PolarsResult<LazyFrame> {
    let source = &settings.crawl;
    let numbers = crawled(settings)?.inner_join(
        recipes.clone().lazy().select([col("recipe"), col("slug")]),
        col("slug"),
        col("slug"),
    );
    Ok(csv(&source.ratings)?
        .inner_join(numbers, col("recipe_id"), col("recipe_id"))
        .select([
            col("user_id").strict_cast(DataType::UInt64).alias("user"),
            col("recipe"),
            col("rating").strict_cast(DataType::UInt8).alias("stars"),
            col("date").str().to_date(StrptimeOptions::default()),
        ]))
}

fn check<const N: usize>(
    table: &'static str,
    frame: &DataFrame,
    rules: [(&'static str, Expr); N],
) -> Result<(), DataError> {
    rules.into_iter().try_for_each(|(rule, holds)| {
        let rows = frame
            .clone()
            .lazy()
            .filter(holds.fill_null(lit(false)).not())
            .collect()
            .context(TableSnafu { table })?
            .height();
        ensure!(rows == 0, InvalidSnafu { table, rule, rows });
        Ok(())
    })
}
