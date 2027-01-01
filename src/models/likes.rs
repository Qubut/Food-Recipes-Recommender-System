//! The likes among the ratings, and who gave them.

use assistant::domain::LIKED_FROM;
use assistant::likes::Likes;
use polars::prelude::{DataFrame, IntoLazy, LazyFrame, col, lit};

use super::ModelError;
use super::sparse::{self, Csr};

/// The rows of a rating table that are likes.
pub fn liked(ratings: &DataFrame) -> LazyFrame {
    let ratings = ratings.clone().lazy();
    ratings.filter(col("stars").gt_eq(lit(LIKED_FROM)))
}

/// One row for each person who liked a dish and one column for each of `recipes` dishes, with a 1
/// where the person liked the dish.
pub fn matrix(ratings: &DataFrame, recipes: usize) -> Result<Csr, ModelError> {
    let likes = liked(ratings)
        .group_by([col("user"), col("recipe")])
        .agg([])
        .select([
            sparse::position("user").alias("row"),
            col("recipe").alias("col"),
            lit(1.0f32).alias("value"),
        ])
        .collect()?;
    let people = likes.column("row")?.n_unique()?;
    sparse::csr(&likes, (people, recipes))
}

/// Who liked each of `recipes` dishes. Somebody who liked a single dish is left out, because they
/// can never have liked two.
pub fn build(ratings: &DataFrame, recipes: usize) -> Result<Likes, ModelError> {
    let dishes = col("recipe").n_unique().over([col("user")])?;
    let several = liked(ratings).filter(dishes.gt(lit(1))).collect()?;
    let liked_by = matrix(&several, recipes)?.transpose_view().to_csr();
    let people = liked_by.outer_iterator();
    Ok(Likes(
        people.map(|people| people.indices().to_vec()).collect(),
    ))
}
