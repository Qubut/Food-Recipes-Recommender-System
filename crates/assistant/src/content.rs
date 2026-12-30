//! Content similarity between dishes, from their ingredient lists.
//!
//! Each dish is a unit vector over the ingredient vocabulary. A taste profile is built in the same
//! space, and a score is the cosine between that profile and each dish.

use itertools::izip;
use serde::{Deserialize, Serialize};
use snafu::OptionExt;
use sprs::{CsMatI, CsVecViewI};

use crate::catalogue::{UnknownDish, UnknownDishSnafu};
use crate::domain::Verdict;

/// Settings for [`Content::scores`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentConfig {
    /// Star rating that weighs a dish at zero. Dishes rated above it pull their
    /// neighbours up, dishes rated below it push them down.
    pub neutral: f32,
}

/// Dish-by-ingredient matrix. Row `recipe` is the dish with that number.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "CsMatI<f32, u32>", into = "CsMatI<f32, u32>")]
pub struct Content {
    matrix: CsMatI<f32, u32>,
    /// The same matrix by ingredient, so a score reads only the dishes that share one.
    by_ingredient: CsMatI<f32, u32>,
}

impl From<CsMatI<f32, u32>> for Content {
    fn from(matrix: CsMatI<f32, u32>) -> Self {
        Self {
            by_ingredient: matrix.to_csc(),
            matrix,
        }
    }
}

impl From<Content> for CsMatI<f32, u32> {
    fn from(content: Content) -> Self {
        content.matrix
    }
}

impl Content {
    /// `weights` holds one row per dish and one column per ingredient, a higher weight where the
    /// ingredient says more about the dish.
    pub fn new(mut weights: CsMatI<f32, u32>) -> Self {
        let dishes = weights.outer_iterator_mut();
        dishes.for_each(|mut dish| dish.unit_normalize());
        weights.into()
    }

    /// Cosine of every dish with the taste profile of the verdicts.
    ///
    /// Each verdict weighs its dish by its stars minus `config.neutral`, so a dish rated
    /// below neutral pushes its neighbours below zero. Profiles whose weights all cancel
    /// give zero scores.
    pub fn scores(
        &self,
        verdicts: &[Verdict],
        config: &ContentConfig,
    ) -> Result<Vec<f32>, UnknownDish> {
        let mut profile = vec![0.0_f32; self.matrix.cols()];
        verdicts.iter().try_for_each(|verdict| {
            let weight = f32::from(verdict.stars.into_inner()) - config.neutral;
            let dish = self.dish(verdict.recipe)?;
            let ingredients = dish.iter();
            ingredients.for_each(|(ingredient, value)| profile[ingredient] += weight * value);
            Ok(())
        })?;
        let length = profile.iter().map(|weight| weight * weight).sum::<f32>();
        let length = length.sqrt().max(f32::MIN_POSITIVE);
        profile.iter_mut().for_each(|weight| *weight /= length);
        Ok(self.along(&profile))
    }

    /// Cosine of every dish with one dish; entry `recipe` is 1 for any dish with an ingredient.
    pub fn similar(&self, recipe: u32) -> Result<Vec<f32>, UnknownDish> {
        Ok(self.along(&self.dish(recipe)?.to_dense().to_vec()))
    }

    /// Cosine of `recipe` with each of `others`, without scoring the rest of the table.
    pub fn similarity(&self, recipe: u32, others: &[u32]) -> Result<Vec<f32>, UnknownDish> {
        let dish = self.dish(recipe)?;
        others
            .iter()
            .map(|&other| Ok(dish.dot(&self.dish(other)?)))
            .collect()
    }

    /// The product of every dish with one weight per ingredient.
    fn along(&self, profile: &[f32]) -> Vec<f32> {
        let mut scores = vec![0.0; self.matrix.rows()];
        izip!(profile, self.by_ingredient.outer_iterator())
            .filter(|(weight, _)| **weight != 0.0)
            .for_each(|(weight, dishes)| {
                let dishes = dishes.iter();
                dishes.for_each(|(dish, value)| scores[dish] += weight * value);
            });
        scores
    }

    fn dish(&self, recipe: u32) -> Result<CsVecViewI<'_, f32, u32>, UnknownDish> {
        self.matrix
            .outer_view(recipe as usize)
            .context(UnknownDishSnafu { recipe })
    }
}
