//! EASE (Steck, 2019): how well the likes of a dish can be told from the likes of the others.

use anyhow::{Context, Result, anyhow};
use faer::linalg::solvers::DenseSolveCore;
use faer::{MatRef, Side};
use food_counsellor::models::ModelError;
use food_counsellor::models::sparse::{Csr, from_entries};
use itertools::{Itertools, izip};
use ndarray::{Array1, Array2};

/// The weights between the most liked dishes, for which the dense matrix fits in memory.
pub struct Ease {
    /// One row per dish of the catalogue and one column per kept dish, with a 1 where they are the same.
    kept: Csr,
    weights: Array2<f32>,
}

impl Ease {
    /// With `X` the likes and `P` the inverse of `XᵀX + ridge·I`, the weights are `-P / diag(P)`.
    ///
    /// The diagonal needs no zeros, because it only scores dishes the person already liked, and no
    /// list shows those.
    pub fn fit(likes: &Csr, dishes: usize, ridge: f32) -> Result<Self> {
        let fans = likes.transpose_view().to_csr();
        let fans = fans.outer_iterator().map(|dish| dish.nnz()).collect_vec();
        let best = (0..fans.len() as u32).k_largest_by_key(dishes, |dish| fans[*dish as usize]);
        let kept = izip!(best, 0..).map(|(dish, column)| (dish, column, 1.0));
        let kept = from_entries((fans.len(), dishes), kept.collect())?;

        let likes = likes * &kept;
        let ridge = Array2::<f32>::eye(dishes) * ridge;
        let shared = (&likes.transpose_view() * &likes).to_dense() + ridge;
        let shared = shared.as_slice().context("the matrix is not contiguous")?;
        let inverse = MatRef::from_row_major_slice(shared, dishes, dishes)
            .llt(Side::Lower)
            .map_err(|error| anyhow!("the matrix has no inverse: {error:?}"))?
            .inverse();
        let inverse = Array2::from_shape_fn((dishes, dishes), |place| inverse[place]);
        Ok(Self {
            weights: -&inverse / inverse.diag(),
            kept,
        })
    }

    /// The score of every dish for somebody who liked the dishes `liked`; zero for a dish not kept.
    pub fn scores(&self, liked: &[u32]) -> Result<Vec<f32>, ModelError> {
        let mine = liked.iter().unique().map(|&dish| (0, dish, 1.0));
        let mine = from_entries((1, self.kept.rows()), mine.collect())?;
        let scores: Array2<f32> = &(&mine * &self.kept) * &self.weights;
        let scores: Array1<f32> = &self.kept * &scores.row(0);
        Ok(scores.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dish_liked_together_with_another_is_suggested_with_it() {
        // Dishes 0 and 1 share their fans, dish 2 has its own.
        let likes = [(0, 0), (0, 1), (1, 0), (1, 1), (2, 2), (3, 2)];
        let likes = likes.map(|(person, dish)| (person, dish, 1.0)).to_vec();
        let ease = Ease::fit(&from_entries((4, 3), likes).unwrap(), 3, 1.0).unwrap();
        let scores = ease.scores(&[0]).unwrap();
        // By hand: XᵀX + I = [[3, 2, 0], [2, 3, 0], [0, 0, 3]], so the weight from 0 to 1 is 2/3.
        assert!((scores[1] - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(scores[2], 0.0);
    }
}
