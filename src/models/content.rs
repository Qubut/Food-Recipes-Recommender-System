//! Weighs the ingredients of every dish for the content model: an ingredient counts by its
//! inverse document frequency, so a rare one says more than a staple.

use assistant::content::Content;
use polars::prelude::{
    DataFrame, DataType, ExplodeOptions, IntoLazy, LazyFrame, col, cols, len, lit,
};

use super::ModelError;
use super::sparse;

/// One row of `recipe` and `ingredients` for each distinct ingredient of each dish.
pub fn uses(recipes: &DataFrame) -> LazyFrame {
    let lists = recipes.clone().lazy();
    let lists = lists.select([col("recipe"), col("ingredients")]);
    let only_names = ExplodeOptions {
        empty_as_null: false,
        keep_nulls: false,
    };
    let names = lists.explode(cols(["ingredients"]), only_names);
    names.unique(None, Default::default())
}

/// The content model of a recipe table with a list column `ingredients`. An ingredient missing from
/// every dish gets no column.
pub fn build(recipes: &DataFrame) -> Result<Content, ModelError> {
    let dishes = recipes.height();
    let rarity = lit(1.0 + dishes as f64) / (col("dishes").cast(DataType::Float64) + lit(1.0));
    let vocabulary = uses(recipes)
        .group_by([col("ingredients")])
        .agg([len().alias("dishes")])
        .select([
            col("ingredients"),
            sparse::position("ingredients").alias("col"),
            (rarity.log(lit(std::f64::consts::E)) + lit(1.0)).alias("value"),
        ])
        .collect()?;
    let shape = (dishes, vocabulary.height());
    let weights = uses(recipes)
        .inner_join(vocabulary.lazy(), col("ingredients"), col("ingredients"))
        .select([col("recipe").alias("row"), col("col"), col("value")])
        .collect()?;
    Ok(Content::new(sparse::csr(&weights, shape)?))
}
