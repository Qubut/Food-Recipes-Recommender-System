//! Labels the recipes of food.com with what each is served as.
//!
//! People there tag a recipe with its course, so their recipes can teach the kind of a dish that no
//! category settles. The result is a table of its own, because the recipe file is too large to keep.

use std::collections::{BTreeMap, BTreeSet};

use assistant::catalogue::Kind;
use itertools::Itertools;
use polars::prelude::{DataFrame, Expr, NamedFrom, PolarsResult, Series, col, element, lit};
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
    let whole = |column| col(column).str().ends_with(lit("]"));
    let recipes = parquet(&config.source)?
        // A value in the last column means that the row was cut at the wrong commas.
        .filter(col("column12").fill_null(lit("")).eq(lit("")))
        .filter(
            whole("tags")
                .and(whole("ingredients"))
                .and(col("name").is_not_null()),
        )
        .select([col("name"), listed("ingredients"), listed("tags")])
        .collect()?;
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

    use super::*;
    use crate::settings::Settings;

    #[test]
    fn several_courses_settle_nothing_unless_one_goes_with_the_other() {
        let config = Settings::load(Path::new("settings.toml")).unwrap().kinds;
        let kind =
            |tags: &[&str]| config.tagged(&tags.iter().map(ToString::to_string).collect_vec());
        assert_eq!(kind(&["desserts", "easy"]), Some(Kind::Dessert));
        assert_eq!(kind(&["easy"]), None);
        assert_eq!(kind(&["main-dish", "side-dishes"]), None);
        assert_eq!(kind(&["salads", "desserts"]), Some(Kind::Dessert));
        assert_eq!(kind(&["sandwiches", "snacks"]), Some(Kind::Main));
        assert_eq!(kind(&["sandwiches", "desserts"]), Some(Kind::Dessert));
        assert_eq!(kind(&["condiments-etc", "side-dishes"]), Some(Kind::Sauce));
        assert_eq!(kind(&["condiments-etc", "main-dish"]), None);
        assert_eq!(kind(&["salad-dressings", "main-dish"]), Some(Kind::Sauce));
    }
}
