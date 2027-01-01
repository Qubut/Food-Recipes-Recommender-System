//! What the data looks like before anything is learned from it: its size, its gaps and errors, who
//! rates, what gets rated, and what the dishes are made of.

use anyhow::Result;
use food_counsellor::data::{NUTRITION, csv};
use food_counsellor::eval::evaluation::relevant;
use food_counsellor::models::content;
use polars::prelude::{
    DataFrame, DataType, Expr, IntoLazy, LazyFrame, PolarsResult, QuantileMethod,
    SortMultipleOptions, col, cols, concat, len, lit,
};

use crate::lab::{Energy, Lab};

pub fn run(lab: &Lab) -> Result<()> {
    let config = &lab.config.explore;
    let ratings = || lab.tables.ratings.clone().lazy();
    let recipes = || lab.tables.recipes.clone().lazy();
    let uses = || content::uses(&lab.tables.recipes);
    let foods = counts(uses(), "ingredients").limit(config.ingredients);
    let explorations = [
        ("sizes", sizes(lab)?),
        ("stars", counts(ratings(), "stars")),
        ("years", years(ratings())),
        ("ratings-per-person", often(ratings(), "user")),
        ("ratings-per-dish", often(ratings(), "recipe")),
        ("concentration", concentration(lab)),
        ("periods", periods(lab)?),
        ("newcomers", newcomers(lab)),
        ("recipes", spread(recipes(), &config.levels)?),
        ("missing", recipes().null_count()),
        ("energy", energy(recipes(), &config.energy)),
        ("kinds", kinds(recipes())),
        ("ingredients", foods),
        ("uses-per-ingredient", often(uses(), "ingredients")),
        ("same-name", often(recipes(), "name")),
        ("season", season(ratings(), recipes())?),
    ];
    let mut explorations = explorations.into_iter();
    explorations.try_for_each(|(name, table)| lab.save(name, table))
}

/// How many rows each value of `key` has, the most frequent first.
fn counts(table: LazyFrame, key: &str) -> LazyFrame {
    let counts = table.group_by([col(key)]).agg([len().alias("count")]);
    counts.sort(["count"], descending())
}

fn descending() -> SortMultipleOptions {
    SortMultipleOptions::default().with_order_descending(true)
}

/// How many values of `key` appear once, twice, and so on.
fn often(table: LazyFrame, key: &str) -> LazyFrame {
    let times = table.group_by([col(key)]).agg([len().alias("times")]);
    let often = times.group_by([col("times")]).agg([len().alias("count")]);
    often.sort(["times"], Default::default())
}

fn share(rows: Expr) -> Expr {
    rows.cast(DataType::Float64).mean()
}

/// Rows of the raw files, and what is left after the recipes are matched.
fn sizes(lab: &Lab) -> PolarsResult<LazyFrame> {
    let crawl = &lab.settings.crawl;
    let rated = lab.tables.ratings.clone().lazy();
    let sizes = [
        (
            "recipes of the course",
            csv(&lab.settings.recipes.path)?,
            len(),
        ),
        ("recipes of the crawl", csv(&crawl.recipes)?, len()),
        ("ratings of the crawl", csv(&crawl.ratings)?, len()),
        ("ratings kept", rated.clone(), len()),
        ("people", rated.clone(), col("user").n_unique()),
        ("dishes rated", rated, col("recipe").n_unique()),
    ];
    let named = sizes.map(|(name, table, size)| {
        let size = size.cast(DataType::UInt64).alias("rows");
        table.select([lit(name).alias("table"), size])
    });
    concat(named, Default::default())
}

/// Ratings, active people and mean stars of each year.
fn years(ratings: LazyFrame) -> LazyFrame {
    ratings
        .group_by([col("date").dt().year().alias("year")])
        .agg([
            len().alias("ratings"),
            col("user").n_unique().alias("people"),
            col("stars").mean(),
        ])
        .sort(["year"], Default::default())
}

/// The share of all ratings that the most rated dishes hold, by their share of the catalogue.
fn concentration(lab: &Lab) -> LazyFrame {
    let real = |part: Expr| part.cast(DataType::Float64);
    let recipes = lab.tables.recipes.height() as f64;
    let ratings = lab.tables.ratings.clone().lazy();
    counts(ratings, "recipe")
        .with_row_index("place", Some(1))
        .select([
            col("place"),
            (real(col("place")) / lit(recipes)).alias("dishes"),
            (real(col("count").cum_sum(false)) / real(col("count").sum())).alias("ratings"),
        ])
        .filter((col("place") % lit(lab.config.explore.curve_step)).eq(lit(1)))
}

fn periods(lab: &Lab) -> PolarsResult<LazyFrame> {
    let split = &lab.split;
    let period = |(name, part): (&str, &DataFrame)| {
        part.clone().lazy().select([
            lit(name).alias("period"),
            col("date").min().alias("first"),
            col("date").max().alias("last"),
            len().alias("ratings"),
            col("user").n_unique().alias("people"),
        ])
    };
    let parts = [
        ("train", &split.train),
        ("validation", &split.validation),
        ("test", &split.test),
    ];
    concat(parts.map(period), Default::default())
}

/// How much is known of the people of the test period before it begins.
fn newcomers(lab: &Lab) -> LazyFrame {
    let hits = relevant(&lab.split.known, &lab.split.test, &lab.settings.evaluation);
    hits.group_by([col("group")]).agg([
        col("user").n_unique().alias("people"),
        len().alias("likes to find"),
    ])
}

/// The value of every number of a recipe below which each share of `levels` lies.
fn spread(recipes: LazyFrame, levels: &[f64]) -> PolarsResult<LazyFrame> {
    let columns = ["minutes", "steps", "ingredient_count", "serving"].into_iter();
    let columns: Vec<&str> = columns.chain(NUTRITION).collect();
    let level = |&level: &f64| {
        let values = cols(columns.clone()).as_expr().cast(DataType::Float64);
        let values = values.quantile(lit(level), QuantileMethod::Nearest);
        recipes.clone().select([lit(level).alias("level"), values])
    };
    let levels: Vec<LazyFrame> = levels.iter().map(level).collect();
    concat(levels, Default::default())
}

/// How often the stated energy agrees with what the macronutrients give.
fn energy(recipes: LazyFrame, config: &Energy) -> LazyFrame {
    let given = config.kcal_per_gram.iter();
    let given = given.map(|(name, kcal)| col(name) * lit(*kcal));
    let given = given.fold(lit(0.0), |sum, part| sum + part);
    let off = (col("kcal") - given).abs();
    let within = |part: f64| off.clone().lt_eq(lit(part) * col("kcal"));
    recipes.select([
        share(within(config.right)).alias("right"),
        share(within(config.wrong).not()).alias("wrong"),
        share(col("kcal").eq(lit(0.0))).alias("no energy"),
        share(col("serving_source").eq(lit("measured"))).alias("serving measured"),
    ])
}

/// Dishes of each kind, and what the middle one asks for and gives.
fn kinds(recipes: LazyFrame) -> LazyFrame {
    let served = (col("kcal") * col("serving") / lit(100.0)).median();
    recipes
        .group_by([col("kind")])
        .agg([
            len().alias("dishes"),
            served.alias("kcal per serving"),
            cols(["minutes", "steps", "ingredient_count"])
                .as_expr()
                .median(),
        ])
        .sort(["dishes"], descending())
}

/// The ratings each kind of dish gets in each month of the year, and their share of the month.
fn season(ratings: LazyFrame, recipes: LazyFrame) -> PolarsResult<LazyFrame> {
    let kinds = recipes.select([col("recipe"), col("kind")]);
    let count = || col("ratings").cast(DataType::Float64);
    let share = count() / count().sum().over([col("month")])?;
    Ok(ratings
        .inner_join(kinds, col("recipe"), col("recipe"))
        .group_by([col("date").dt().month().alias("month"), col("kind")])
        .agg([len().alias("ratings")])
        .with_column(share.alias("share"))
        .sort(["kind", "month"], Default::default()))
}
