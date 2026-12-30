//! Weighs the ingredients of every dish for the content model: an ingredient counts by its
//! inverse document frequency, so a rare one says more than a staple.

use assistant::content::Content;
use polars::prelude::{DataFrame, DataType, ExplodeOptions, IntoLazy, col, cols, len, lit};

use super::ModelError;
use super::sparse;

/// The content model of a recipe table with a list column `ingredients`.
///
/// Each distinct ingredient of a dish counts once, and an ingredient missing from every
/// dish gets no column.
pub fn build(recipes: &DataFrame) -> Result<Content, ModelError> {
    let dishes = recipes.height();
    let pairs = recipes
        .clone()
        .lazy()
        .select([col("recipe"), col("ingredients")])
        .explode(
            cols(["ingredients"]),
            ExplodeOptions {
                empty_as_null: false,
                keep_nulls: false,
            },
        )
        .select([col("recipe").alias("row"), col("ingredients").alias("term")])
        .group_by([col("row"), col("term")])
        .agg([]);
    let rarity = lit(1.0 + dishes as f64) / (col("df").cast(DataType::Float64) + lit(1.0));
    let vocabulary = pairs
        .clone()
        .group_by([col("term")])
        .agg([len().alias("df")])
        .select([
            col("term"),
            sparse::position("term").alias("col"),
            (rarity.log(lit(std::f64::consts::E)) + lit(1.0)).alias("value"),
        ])
        .collect()?;
    let terms = vocabulary.height();
    let triplets = pairs
        .inner_join(vocabulary.lazy(), col("term"), col("term"))
        .collect()?;
    Ok(Content::new(sparse::csr(&triplets, (dishes, terms))?))
}
