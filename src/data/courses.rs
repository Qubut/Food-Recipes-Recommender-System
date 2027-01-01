//! Labels the recipes of food.com with what each is served as.
//!
//! People there tag a recipe with its course. The labelled recipes teach the kind of the dishes that
//! no category settles.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use assistant::catalogue::Kind;
use itertools::Itertools;
use polars::prelude::{
    DataFrame, Expr, LazyFrame, NamedFrom, PolarsResult, Series, col, element, lit,
};
use serde::Deserialize;
use snafu::ResultExt;

use super::kind::KindConfig;
use super::{DataError, TableSnafu, parquet, save};
use crate::rules::rows;

const COURSES: &str = "courses";

/// Writes the `name`, the `ingredients` and the `kind` of every recipe whose tags settle its kind,
/// and returns how many there are.
pub fn write(config: &KindConfig) -> Result<usize, DataError> {
    let mut courses = labelled(config).context(TableSnafu { table: COURSES })?;
    save(COURSES, &mut courses, &config.courses)?;
    Ok(courses.height())
}

fn labelled(config: &KindConfig) -> PolarsResult<DataFrame> {
    #[derive(Deserialize)]
    struct Row {
        tags: Vec<String>,
    }
    let columns = ["name", "ingredients", "tags"].map(col);
    let recipes = recipes(&config.source)?.select(columns).collect()?;
    let kinds = rows::<Row>(&recipes)?;
    let kinds = kinds.iter().map(|row| config.tagged(&row.tags));
    let kinds = kinds.map(|kind| kind.map(|kind| kind.to_string()));
    let kinds = Series::new("kind".into(), kinds.collect_vec());
    let known = kinds.is_not_null();
    recipes
        .drop("tags")?
        .hstack(&[kinds.into()])?
        .filter(&known)
}

/// The `name`, `steps`, `ingredients` and `tags` of every whole recipe of food.com.
pub fn recipes(source: &Path) -> PolarsResult<LazyFrame> {
    let whole = |column| col(column).str().ends_with(lit("]"));
    let recipes = parquet(source)?
        // A value in the last column means that the row was cut at the wrong commas.
        .filter(col("column12").fill_null(lit("")).eq(lit("")))
        .filter(
            whole("tags")
                .and(whole("ingredients"))
                .and(col("name").is_not_null()),
        );
    let columns = [
        col("name"),
        col("steps"),
        listed("ingredients"),
        listed("tags"),
    ];
    Ok(recipes.select(columns))
}

/// The names in a cell that holds a list as text, each in single or double quotes. The file doubles
/// the double quotes.
fn listed(column: &str) -> Expr {
    col(column)
        .str()
        .replace_all(lit("\"\""), lit("\""), true)
        .str()
        .extract_all(lit(r#"'[^']*'|"[^"]*""#))
        .list()
        .eval(element().str().strip_chars(lit("'\"")))
}

impl KindConfig {
    /// What a recipe with these tags is served as. One with several courses teaches nothing, except
    /// that a salad that is also a dessert is a dessert, a sandwich is a meal, and a sauce for a
    /// side is a sauce.
    fn tagged(&self, tags: &[String]) -> Option<Kind> {
        let named = |kinds: &BTreeMap<String, Kind>| -> BTreeSet<Kind> {
            tags.iter()
                .filter_map(|tag| kinds.get(tag))
                .copied()
                .collect()
        };
        let (kinds, sure) = (named(&self.tags), named(&self.sure));
        let meal = kinds.contains(&Kind::Main);
        let sweet = kinds.contains(&Kind::Dessert);
        let sauce = kinds.contains(&Kind::Sauce) && !meal && !sweet;
        let settled = [
            (Kind::Sauce, sauce || sure.contains(&Kind::Sauce)),
            (Kind::Dessert, kinds == [Kind::Salad, Kind::Dessert].into()),
            (Kind::Main, sure.contains(&Kind::Main) && !sweet),
        ];
        let settled = settled.into_iter().find(|(_, holds)| *holds);
        settled
            .map(|(kind, _)| kind)
            .or_else(|| kinds.into_iter().exactly_one().ok())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rstest::rstest;

    use super::*;
    use crate::settings::Settings;

    #[rstest]
    #[case(["desserts", "easy"], Some(Kind::Dessert))]
    #[case(["easy", "quick"], None)]
    #[case(["main-dish", "side-dishes"], None)]
    #[case(["salads", "desserts"], Some(Kind::Dessert))]
    #[case(["sandwiches", "snacks"], Some(Kind::Main))]
    #[case(["sandwiches", "desserts"], Some(Kind::Dessert))]
    #[case(["condiments-etc", "side-dishes"], Some(Kind::Sauce))]
    #[case(["condiments-etc", "main-dish"], None)]
    #[case(["salad-dressings", "main-dish"], Some(Kind::Sauce))]
    fn several_courses_settle_nothing_unless_one_goes_with_the_other(
        #[case] tags: [&str; 2],
        #[case] kind: Option<Kind>,
    ) {
        let config = Settings::load(Path::new("settings.toml")).unwrap().kinds;
        assert_eq!(config.tagged(&tags.map(str::to_owned)), kind);
    }
}
