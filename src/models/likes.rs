//! The likes among the ratings, and who gave them.

use assistant::domain::LIKED_FROM;
use assistant::likes::Likes;
use itertools::izip;
use polars::prelude::{DataFrame, IntoLazy, LazyFrame, PolarsResult, col, len, lit};

use super::sparse;

/// The rows of a rating table that are likes.
pub fn liked(ratings: &DataFrame) -> LazyFrame {
    let ratings = ratings.clone().lazy();
    ratings.filter(col("stars").gt_eq(lit(LIKED_FROM)))
}

/// Who liked each of `recipes` dishes. Somebody who liked a single dish is left out, because they
/// can never have liked two.
pub fn build(ratings: &DataFrame, recipes: usize) -> PolarsResult<Likes> {
    let likes = liked(ratings)
        .group_by([col("user"), col("recipe")])
        .agg([])
        .filter(len().over([col("user")])?.gt(lit(1)))
        .select([col("recipe"), sparse::position("user").alias("person")])
        .collect()?;
    let dishes = likes.column("recipe")?.u32()?.into_no_null_iter();
    let people = likes.column("person")?.u32()?.into_no_null_iter();
    let mut liked_by = vec![Vec::new(); recipes];
    izip!(dishes, people).for_each(|(dish, person)| liked_by[dish as usize].push(person));
    liked_by
        .iter_mut()
        .for_each(|people| people.sort_unstable());
    Ok(Likes(liked_by))
}
