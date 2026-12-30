//! Serving sizes in grams for each recipe.
//!
//! The crawl knows a recipe's nutrition per serving and the course knows it per 100 g, so
//! the serving follows from the energy: grams = 100 * serving kcal / kcal per 100 g. A
//! recipe is measured only when its protein, fat and carbohydrate agree with that serving
//! too. Every other recipe takes the median serving of its most similar measured recipes.

use itertools::{Itertools, izip};
use polars::prelude::{
    ChunkQuantile, DataFrame, DataType, Expr, Float32Chunked, IntoLazy, NULL, NamedFrom,
    PolarsResult, Series, col, lit, when,
};
use serde::Deserialize;
use snafu::{OptionExt, ResultExt};

use super::{DataError, NUTRITION, NoneMeasuredSnafu, RECIPES, TableSnafu, crawled};
use crate::models::{ModelError, content};
use crate::settings::Settings;

/// The rules that measure a serving.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServingConfig {
    /// Share of a macronutrient's expected value that the serving may differ by.
    pub relative_tolerance: f64,
    /// Grams a macronutrient may differ by, on top of the relative tolerance.
    pub absolute_tolerance: f64,
    /// Measured recipes whose median gives the serving of a recipe without one.
    pub neighbours: usize,
}

/// Adds `serving` (grams) and `serving_source` (`measured` or `similar`) to the recipe table. A
/// recipe that shares no ingredient with a measured one takes the median of all of them.
pub fn attach(settings: &Settings, recipes: DataFrame) -> Result<DataFrame, DataError> {
    let table = TableSnafu { table: RECIPES };
    let measured = measured(settings, &recipes).context(table)?;
    let overall = median(measured.iter().flatten()).context(NoneMeasuredSnafu)?;
    let content = content::build(&recipes)?;
    let neighbours = settings.serving.neighbours;
    let servings: Vec<f32> = izip!(0_u32.., &measured)
        .map(|(recipe, grams)| match grams {
            Some(grams) => Ok(*grams),
            None => {
                let alike = content.similar(recipe).map_err(ModelError::from)?;
                Ok(neighbour_median(&alike, &measured, neighbours).unwrap_or(overall))
            }
        })
        .collect::<Result<_, DataError>>()?;
    let source = measured.iter();
    let source = source
        .map(|grams| grams.map_or("similar", |_| "measured"))
        .collect_vec();
    let columns = [
        Series::new("serving".into(), servings).into(),
        Series::new("serving_source".into(), source).into(),
    ];
    recipes.hstack(&columns).context(table)
}

/// Grams of each recipe, in table order, where the crawl's nutrition agrees with the course.
fn measured(settings: &Settings, recipes: &DataFrame) -> PolarsResult<Vec<Option<f32>>> {
    let config = &settings.serving;
    let course = |name: &str| col(name).cast(DataType::Float64);
    // The join marks the columns of the crawl, which has the same names.
    let served = |name: &str| col(format!("{name}_right")).cast(DataType::Float64);
    // Grams of the serving, from its energy and the course's energy per 100 g.
    let grams = lit(100.0) * served("kcal") / course("kcal");
    let agrees = |name| -> Expr {
        let expected = course(name) * grams.clone() / lit(100.0);
        let within = expected.clone().abs() * lit(config.relative_tolerance);
        let off = (served(name) - expected).abs();
        off.lt_eq(within + lit(config.absolute_tolerance))
    };
    let agreeing = course("kcal")
        .gt(lit(0.0))
        .and(served("kcal").gt(lit(0.0)))
        .and(agrees("protein"))
        .and(agrees("fat"))
        .and(agrees("carbohydrates"))
        .fill_null(lit(false));
    let columns = ["recipe", "slug"].into_iter().chain(NUTRITION).map(col);
    let table = recipes
        .clone()
        .lazy()
        .select(columns.collect_vec())
        .left_join(crawled(settings)?, col("slug"), col("slug"))
        .sort(["recipe"], Default::default())
        .select([when(agreeing)
            .then(grams.cast(DataType::Float32))
            .otherwise(lit(NULL))])
        .collect()?;
    Ok(table.columns()[0].f32()?.iter().collect())
}

/// Median serving of the `most` recipes similar to the one judged that have a serving, or `None`
/// when none of those shares an ingredient with it. `alike[j]` is its similarity with recipe `j`.
fn neighbour_median(alike: &[f32], servings: &[Option<f32>], most: usize) -> Option<f32> {
    let near = izip!(alike, servings)
        .filter_map(|(alike, serving)| Some((alike, serving.as_ref()?)))
        .filter(|(alike, _)| **alike > 0.0)
        .enumerate()
        .k_smallest_by(most, |(row, a), (other, b)| {
            b.0.total_cmp(a.0).then(row.cmp(other))
        });
    median(near.map(|(_, (_, serving))| serving))
}

/// Median of the values; an even count averages the two middle values.
fn median<'a>(values: impl IntoIterator<Item = &'a f32>) -> Option<f32> {
    let values = values.into_iter().copied().collect();
    Float32Chunked::from_vec(Default::default(), values).median()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbour_median_uses_the_k_most_similar_measured_recipes() {
        let alike = [0.9, 0.8, 0.0, 0.7, 0.95];
        let servings = [Some(100.0), Some(50.0), Some(10.0), Some(200.0), None];
        assert_eq!(neighbour_median(&alike, &servings, 2), Some(75.0));
        assert_eq!(neighbour_median(&alike, &servings, 3), Some(100.0));
        assert_eq!(neighbour_median(&alike, &[None; 5], 2), None);
    }
}
