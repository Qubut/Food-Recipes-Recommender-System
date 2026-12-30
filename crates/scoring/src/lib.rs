//! The scoring stage of the recommender: how much of what a person wishes a dish gives.
//!
//! A dish misses a wish by some amount, and a wish leaves some room to miss it. The dish earns the share of the wish's
//! weight that its miss leaves of the room. A dish has five [`Features`], each a share of [`FULL`], a person has one
//! weight for each, and the dish that misses the fewest points is the best.
//!
//! Points are whole numbers, so the same request gives the same order on every machine.
#[cfg(verus_only)]
use vstd::arithmetic::{
    div_mod::{
        lemma_div_basics, lemma_div_is_ordered, lemma_div_multiples_vanish,
        lemma_multiply_divide_le,
    },
    mul::{lemma_mul_inequality, lemma_mul_upper_bound},
};
use vstd::contrib::auto_spec;
use vstd::prelude::*;

verus! {

/// A feature given in full, and the largest weight. It is a power of two, so a share of it needs no division, and small
/// enough that a product of two amounts fits 64 bits.
pub const FULL: u32 = 0x4000_0000;

/// What a person wishes from a dish, and how the dish does.
#[derive(Clone, Copy, Debug)]
pub struct Wish {
    /// Points for a dish that does not miss.
    pub weight: u32,
    pub miss: u32,
    /// The miss from which a dish earns nothing. Without room, no dish earns anything.
    pub room: u32,
}

/// The points a dish earns for one wish: all of the weight when it does not miss, and evenly less up to the room.
#[auto_spec]
pub fn points(wish: Wish) -> (p: u32) {
    let left = wish.room.saturating_sub(wish.miss);
    proof {
        lemma_mul_upper_bound(left as int, u32::MAX as int, wish.weight as int, u32::MAX as int);
        lemma_mul_inequality(left as int, wish.room as int, wish.weight as int);
    }
    (left as u64 * wish.weight as u64).checked_div(wish.room as u64).unwrap_or(0) as u32
}

/// A dish that misses by less never earns less, and none earns more than the weight.
pub proof fn a_smaller_miss_earns_no_less(near: Wish, far: Wish)
    requires
        near.miss <= far.miss,
        near.weight == far.weight,
        near.room == far.room,
    ensures
        points(far) <= points(near) <= near.weight,
{
    let (room, weight) = (near.room as int, near.weight as int);
    let (more, fewer) = (
        near.room.saturating_sub(near.miss) as int,
        far.room.saturating_sub(far.miss) as int,
    );
    lemma_mul_upper_bound(room, u32::MAX as int, weight, u32::MAX as int);
    lemma_mul_inequality(fewer, more, weight);
    lemma_mul_inequality(more, room, weight);
    if room > 0 {
        lemma_div_is_ordered(fewer * weight, more * weight, room);
        lemma_multiply_divide_le(more * weight, room, weight);
    }
}

/// A dish that misses nothing earns the whole weight, and one that misses all the room earns nothing.
pub proof fn a_wish_met_earns_its_weight(wish: Wish)
    ensures
        wish.miss == 0 && wish.room > 0 ==> points(wish) == wish.weight,
        wish.miss >= wish.room ==> points(wish) == 0,
{
    let (room, weight) = (wish.room as int, wish.weight as int);
    lemma_mul_upper_bound(room, u32::MAX as int, weight, u32::MAX as int);
    assert(0 * weight == 0);
    if room > 0 {
        lemma_div_multiples_vanish(weight, room);
        lemma_div_basics(room);
    }
}

/// How much a dish gives of each thing a person can weigh, as shares of [`FULL`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Features {
    pub nutrition: u32,
    pub effort: u32,
    pub pantry: u32,
    pub taste: u32,
    pub novelty: u32,
}

/// How much a person wishes each of them, as shares of the largest weight.
#[derive(Clone, Copy, Debug)]
pub struct Weights {
    pub nutrition: u32,
    pub effort: u32,
    pub pantry: u32,
    pub taste: u32,
    pub novelty: u32,
}

/// The points a dish earns with one feature.
#[auto_spec]
pub fn earned_in(weight: u32, feature: u32) -> (p: u32) {
    points(Wish { weight, miss: FULL.saturating_sub(feature), room: FULL })
}

broadcast proof fn no_feature_earns_more_than_its_weight(weight: u32, feature: u32)
    ensures
        #[trigger] earned_in(weight, feature) <= weight,
{
    let wish = Wish { weight, miss: FULL.saturating_sub(feature), room: FULL };
    a_smaller_miss_earns_no_less(wish, wish);
}

/// The points a dish misses in one feature.
#[auto_spec]
pub fn missed_in(weight: u32, feature: u32) -> (m: u32) {
    weight.saturating_sub(earned_in(weight, feature))
}

/// The points a dish misses for its score. Novelty is left to ordering.
#[auto_spec]
pub fn missed(weights: Weights, features: Features) -> (m: u64) {
    let of_meal = missed_in(weights.nutrition, features.nutrition) as u64 + missed_in(
        weights.effort,
        features.effort,
    ) as u64;
    of_meal + missed_in(weights.pantry, features.pantry) as u64 + missed_in(
        weights.taste,
        features.taste,
    ) as u64
}

impl Weights {
    /// These weights without taste, for what a dish is worth before any rating counts.
    pub fn without_taste(self) -> (rest: Self)
        ensures
            rest == (Weights { taste: 0, ..self }),
    {
        Weights { taste: 0, ..self }
    }
}

/// Taste only adds its own points, so what a dish misses otherwise can be counted once and kept while ratings change.
pub proof fn taste_adds_its_own_points(weights: Weights, features: Features)
    ensures
        missed(weights, features) == missed(Weights { taste: 0, ..weights }, features) + missed_in(
            weights.taste,
            features.taste,
        ),
{
}

/// The points a dish earns for its score: those of its four features together.
#[auto_spec]
pub fn earned(weights: Weights, features: Features) -> (p: u64) {
    let of_meal = earned_in(weights.nutrition, features.nutrition) as u64 + earned_in(
        weights.effort,
        features.effort,
    ) as u64;
    of_meal + earned_in(weights.pantry, features.pantry) as u64 + earned_in(
        weights.taste,
        features.taste,
    ) as u64
}

/// The dish that misses fewer points is the one that earns more, so the score shown agrees with the order.
pub proof fn missing_less_is_earning_more(weights: Weights, one: Features, other: Features)
    requires
        weights.nutrition <= FULL && weights.effort <= FULL && weights.pantry <= FULL
            && weights.taste <= FULL,
    ensures
        missed(weights, one) <= missed(weights, other) <==> earned(weights, one) >= earned(
            weights,
            other,
        ),
{
    broadcast use no_feature_earns_more_than_its_weight;

}

/// The points a dish misses before any pick for the list: those of its score, and those for being like a dish
/// the person knows.
#[auto_spec]
pub fn missed_for_the_list(weights: Weights, features: Features) -> (m: u64) {
    missed(weights, features).saturating_add(missed_in(weights.novelty, features.novelty) as u64)
}

/// A dish that gives at least as much of every feature never ranks behind on points.
pub proof fn giving_more_misses_no_more(weights: Weights, more: Features, less: Features)
    requires
        more.nutrition >= less.nutrition,
        more.effort >= less.effort,
        more.pantry >= less.pantry,
        more.taste >= less.taste,
        more.novelty >= less.novelty,
    ensures
        missed(weights, more) <= missed(weights, less),
        missed_for_the_list(weights, more) <= missed_for_the_list(weights, less),
{
    let wish = |weight: u32, feature: u32|
        Wish { weight, miss: FULL.saturating_sub(feature), room: FULL };
    a_smaller_miss_earns_no_less(
        wish(weights.nutrition, more.nutrition),
        wish(weights.nutrition, less.nutrition),
    );
    a_smaller_miss_earns_no_less(
        wish(weights.effort, more.effort),
        wish(weights.effort, less.effort),
    );
    a_smaller_miss_earns_no_less(
        wish(weights.pantry, more.pantry),
        wish(weights.pantry, less.pantry),
    );
    a_smaller_miss_earns_no_less(wish(weights.taste, more.taste), wish(weights.taste, less.taste));
    a_smaller_miss_earns_no_less(
        wish(weights.novelty, more.novelty),
        wish(weights.novelty, less.novelty),
    );
}

} // verus!
impl Wish {
    /// As near to `target` as possible; being off by the whole target earns nothing.
    pub fn near(weight: u32, amount: u32, target: u32) -> Self {
        Self {
            weight,
            miss: amount.abs_diff(target),
            room: target,
        }
    }

    /// As low as possible between `low` and `high`.
    pub fn low(weight: u32, amount: u32, low: u32, high: u32) -> Self {
        Self {
            weight,
            miss: amount.saturating_sub(low),
            room: high.saturating_sub(low),
        }
    }

    /// As much of `whole` as possible.
    pub fn most(weight: u32, amount: u32, whole: u32) -> Self {
        Self {
            weight,
            miss: whole.saturating_sub(amount),
            room: whole,
        }
    }
}

/// A measure from 0 to 1 as a share of [`FULL`]. A model score that is no number counts as nothing.
pub fn share(measure: f32) -> u32 {
    (f64::from(measure.clamp(0.0, 1.0)) * FULL as f64) as u32
}

/// A share of [`FULL`] as a number from 0 to 1, for a page to show.
pub fn shown(share: u64) -> f32 {
    (share as f64 / f64::from(FULL)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_score_that_is_no_number_counts_as_nothing() {
        assert_eq!(share(f32::NAN), 0);
        assert_eq!(share(2.0), FULL);
    }

    #[test]
    fn a_dinner_target_prefers_the_dinner_and_a_snack_target_the_sweet() {
        // A 196 kcal sweet and a 600 kcal dinner, against meal targets of a 2000 kcal day.
        let earned = |amount, target| points(Wish::near(FULL, amount, target));
        assert!(earned(600, 650) > earned(196, 650));
        assert!(earned(196, 100) > earned(600, 100));
    }
}
