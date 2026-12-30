//! The learned taste, as the plain numbers a trained model leaves.
//!
//! A person is the mean of the dishes they liked, so leaving one rating out is just a shorter
//! history.

use std::array;

use itertools::{Itertools, izip};
use serde::{Deserialize, Serialize};

use crate::domain::Verdict;

/// Dishes whose scores are added up side by side.
const LANES: usize = 8;

/// Dish vectors in their two roles, as part of a history and as a candidate. A dish is named by its
/// place in `dishes`.
///
/// The factors are whole numbers of 16 bits. Every score reads the whole table, so its size decides
/// both the memory and the time.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Taste {
    /// Most recent liked dishes that describe a person.
    history: usize,
    /// The dishes the model learned, by recipe number and in order. It knows nothing about others.
    pub dishes: Vec<u32>,
    /// The vector of each dish in a history, one after the other.
    #[serde(with = "as_bytes")]
    liked: Vec<i16>,
    /// The candidates in blocks of [`LANES`]: the first factor of each dish of a block, then the
    /// second of each, and so on. Zeros fill the last block.
    #[serde(with = "as_bytes")]
    candidates: Vec<i16>,
    /// What each candidate scores for anybody.
    #[serde(with = "as_bytes")]
    bias: Vec<f32>,
    /// What the product of a liked and a candidate factor of one is worth.
    step: f32,
}

/// Keeps numbers as one block of bytes. Read one by one, a list of millions grows step by step and
/// needs up to three times its size while it does.
mod as_bytes {
    use bytemuck::Pod;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(numbers: &[impl Pod], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_bytes(bytemuck::cast_slice(numbers))
    }

    pub fn deserialize<'a, T: Pod, D: Deserializer<'a>>(from: D) -> Result<Vec<T>, D::Error> {
        <&[u8]>::deserialize(from).map(bytemuck::pod_collect_to_vec)
    }
}

/// The numbers as multiples of one step, the largest of which is 16 bits long.
fn whole(numbers: &[f32]) -> (Vec<i16>, f32) {
    let largest = numbers
        .iter()
        .fold(0.0_f32, |most, number| most.max(number.abs()));
    let step = largest / f32::from(i16::MAX);
    let whole = numbers.iter().map(|number| (number / step).round() as i16);
    (whole.collect(), step)
}

impl Taste {
    /// `liked` and `candidates` hold the vector of each of `dishes`, one after the other, and `bias`
    /// one number for each.
    pub fn new(
        history: usize,
        dishes: Vec<u32>,
        liked: &[f32],
        candidates: &[f32],
        bias: Vec<f32>,
    ) -> Self {
        let factors = liked.len() / dishes.len().max(1);
        let (liked, step_liked) = whole(liked);
        let (candidates, step_candidates) = whole(candidates);
        let places = (0..factors).cartesian_product(0..LANES);
        let places = places.map(|(factor, lane)| lane * factors + factor);
        let places = places.collect_vec();
        let turned = |block: &[i16]| {
            let factor = |&place: &usize| block.get(place).copied().unwrap_or_default();
            places.iter().map(factor).collect_vec()
        };
        let blocks = candidates.chunks((LANES * factors).max(1));
        Self {
            history,
            dishes,
            liked,
            candidates: blocks.flat_map(turned).collect(),
            bias,
            step: step_liked * step_candidates,
        }
    }

    /// The liked dishes that describe a person whose `verdicts` are given latest first. A dish the
    /// model never saw says nothing, so it does not count.
    pub fn history(&self, verdicts: &[Verdict]) -> Vec<usize> {
        let liked = verdicts.iter().filter_map(Verdict::liked);
        liked
            .filter_map(|recipe| self.dishes.binary_search(&recipe).ok())
            .take(self.history)
            .collect()
    }

    /// The score of each of `dishes` for a person with this history.
    pub fn scores(&self, history: &[usize]) -> Vec<f32> {
        let factors = self.liked.len() / self.dishes.len().max(1);
        let share = self.step / history.len().max(1) as f32;
        let person = (0..factors).map(|factor| {
            let liked = history
                .iter()
                .map(|dish| self.liked[dish * factors + factor]);
            liked.map(f32::from).sum::<f32>() * share
        });
        let person = person.collect_vec();
        let blocks = self.candidates.chunks_exact((LANES * factors).max(1));
        let scores = blocks.flat_map(|block| {
            let (block, _) = block.as_chunks::<LANES>();
            izip!(&person, block).fold([0.0; LANES], |total: [f32; LANES], (weight, own)| {
                array::from_fn(|lane| total[lane] + weight * f32::from(own[lane]))
            })
        });
        izip!(scores, &self.bias)
            .map(|(score, bias)| score + bias)
            .collect()
    }
}
