//! Baselines that need no content: popularity and item-to-item collaborative filtering.
//!
//! Both count only liked ratings. The evaluation holds the learned taste and the ingredient
//! similarity against these two, because a model that cannot beat them is not worth its training.

use std::num::NonZeroUsize;

use itertools::{Itertools, izip};
use ndarray::Array1;
use polars::prelude::{DataFrame, DataType, IntoLazy, col, lit};
use serde::Deserialize;
use sprs::CsVecViewI;

use super::ModelError;
use super::likes::liked;
use super::sparse::{self, Csr};

/// Settings for [`Popular`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PopularConfig {
    /// Days after which a like counts half as much as the newest one; `inf` counts every like
    /// fully.
    pub half_life_days: f64,
}

/// Recency-weighted number of liked ratings per dish.
#[derive(Debug, Clone)]
pub struct Popular {
    counts: Array1<f32>,
}

impl Popular {
    /// Sums the weight of the liked ratings of each of `recipes` dishes.
    ///
    /// A like made `d` days before the newest like in `ratings` weighs `0.5^(d / half_life)`.
    pub fn fit(
        ratings: &DataFrame,
        recipes: usize,
        config: &PopularConfig,
    ) -> Result<Self, ModelError> {
        let day = || col("date").cast(DataType::Int32);
        let age = (day().max() - day()).cast(DataType::Float64);
        let frame = liked(ratings)
            .select([
                lit(0u32).alias("row"),
                col("recipe").alias("col"),
                lit(0.5)
                    .pow(age / lit(config.half_life_days))
                    .alias("value"),
            ])
            .group_by([col("row"), col("col")])
            .agg([col("value").sum()])
            .collect()?;
        let counts = sparse::csr(&frame, (1, recipes))?.to_dense();
        Ok(Self {
            counts: counts.row(0).to_owned(),
        })
    }

    /// Liked-rating count of each dish.
    pub fn scores(&self) -> &Array1<f32> {
        &self.counts
    }

    /// Surprisal of each dish: `-log2` of its share of all liked ratings.
    ///
    /// A dish with no liked rating is valued as if it had one, so every value is finite.
    pub fn novelty(&self) -> Array1<f32> {
        let total = self.counts.sum().max(1.0);
        self.counts.mapv(|count| -(count.max(1.0) / total).log2())
    }
}

/// Settings for [`ItemKnn`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemKnnConfig {
    /// Most similar dishes kept for each dish.
    pub neighbours: usize,
    /// Dishes per product block; smaller blocks lower the peak memory.
    pub block_rows: NonZeroUsize,
    /// Shared-user count at which a pair is half-trusted: the cosine is scaled by
    /// `shared / (shared + shrinkage)`. Zero keeps the plain cosine.
    pub shrinkage: f32,
}

/// Shrunk cosine similarity between dishes over the users who liked them, top neighbours only.
#[derive(Debug, Clone)]
pub struct ItemKnn {
    similarity: Csr,
}

impl ItemKnn {
    /// Links each dish to its most similar dishes by the shrunk cosine of their liking users.
    ///
    /// The full dish-by-dish similarity is never materialised: it is computed in row
    /// blocks, and only each row's strongest neighbours are kept.
    pub fn fit(
        ratings: &DataFrame,
        recipes: usize,
        config: &ItemKnnConfig,
    ) -> Result<Self, ModelError> {
        let likes = liked(ratings)
            .group_by([col("user"), col("recipe")])
            .agg([])
            .collect()?;
        let users = likes.column("user")?.n_unique()?;
        let incidence = likes
            .lazy()
            .select([
                sparse::position("user").alias("row"),
                col("recipe").alias("col"),
                lit(1.0f32).alias("value"),
            ])
            .collect()?;
        let incidence = sparse::csr(&incidence, (users, recipes))?;
        let by_item = incidence.transpose_view().to_csr();
        let people = by_item
            .outer_iterator()
            .map(|dish| dish.nnz() as f32)
            .collect_vec();
        // The strongest other dishes of one dish, from the people it shares with each.
        let strongest = |(dish, shared): (usize, CsVecViewI<f32, u32>)| {
            shared
                .iter()
                .filter(|&(other, &both)| other != dish && both > 0.0)
                .map(|(other, &both)| {
                    let cosine = both / (people[dish] * people[other]).sqrt();
                    let trust = both / (both + config.shrinkage);
                    (dish as u32, other as u32, trust * cosine)
                })
                .k_largest_by(config.neighbours, |a, b| {
                    a.2.total_cmp(&b.2).then(b.1.cmp(&a.1))
                })
        };
        let entries = (0..recipes)
            .step_by(config.block_rows.get())
            .flat_map(|first| {
                let last = (first + config.block_rows.get()).min(recipes);
                let shared = &by_item.slice_outer(first..last) * &incidence;
                izip!(first..last, shared.outer_iterator())
                    .flat_map(strongest)
                    .collect_vec()
            })
            .collect();
        Ok(Self {
            similarity: sparse::from_entries((recipes, recipes), entries)?,
        })
    }

    /// Sum of the kept similarities from each liked dish to every dish.
    ///
    /// Repeated liked dishes count once.
    pub fn scores(&self, liked: &[u32]) -> Result<Array1<f32>, ModelError> {
        let liked = liked.iter().unique().map(|&dish| (0, dish, 1.0));
        let indicator = sparse::from_entries((1, self.similarity.rows()), liked.collect())?;
        Ok((&indicator * &self.similarity).to_dense().row(0).to_owned())
    }
}
