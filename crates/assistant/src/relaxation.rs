//! Relaxation: what to offer when filtering leaves nothing.
//!
//! Only the energy and time rules are left out. A diet or an allergy is never relaxed: a dish it
//! forbids comes back only as a different dish, with one ingredient swapped for a substitute and
//! decided again from its new texts.

use std::cmp::Reverse;

use filtering::{Candidate as Cost, Rule, Verdict, excess, keeps, relaxable};
use itertools::{Itertools, izip};
use scoring::{Wish, points};

use crate::catalogue::{Recipe, Swap};
use crate::domain::Request;
use crate::pipeline::{budget, costs};
use crate::retrieval::Candidates;

/// A dish over the energy or time left, with what it exceeds them by. Zero means it does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Excess {
    pub recipe: u32,
    pub minutes: u32,
    pub kcal: u32,
}

/// The dishes that relaxation may offer, least excess first.
///
/// An excess counts as a share of the most any dish exceeds by, energy with the nutrition weight
/// and time with the effort weight. With a time limit, a dish of unknown duration is left out,
/// since its excess is unknown.
pub fn over_budget(candidates: &Candidates, request: &Request) -> Vec<Excess> {
    let budget = budget(request);
    let weights = candidates.weights;
    let exceeded = |cost: Cost, by: fn(&&Rule) -> bool| -> u32 {
        let rules = budget.iter().filter(by);
        let excess = rules.filter_map(|&rule| excess(rule, cost)).sum::<u64>();
        excess.try_into().unwrap_or(u32::MAX)
    };
    let costs = costs(candidates, request);
    let recipes = candidates.catalogue.recipes.iter();
    let over = recipes
        .map(|recipe| (recipe, costs(recipe)))
        .filter(|(recipe, cost)| relaxable(candidates.verdict(recipe.held), &budget, *cost))
        .map(|(recipe, cost)| Excess {
            recipe: recipe.recipe,
            minutes: exceeded(cost, |rule| matches!(rule, Rule::Time(_))),
            kcal: exceeded(cost, |rule| matches!(rule, Rule::Energy(_))),
        })
        .collect_vec();
    let most = |amount: fn(&Excess) -> u32| over.iter().map(amount).max().unwrap_or_default();
    let (most_minutes, most_kcal) = (most(|over| over.minutes), most(|over| over.kcal));
    let earned = |over: &Excess| {
        let energy = Wish {
            weight: weights.nutrition,
            miss: over.kcal,
            room: most_kcal,
        };
        let time = Wish {
            weight: weights.effort,
            miss: over.minutes,
            room: most_minutes,
        };
        u64::from(points(energy)) + u64::from(points(time))
    };
    over.iter()
        .copied()
        .sorted_by_cached_key(|over| (Reverse(earned(over)), over.recipe))
        .collect()
}

/// Dishes within the energy and time left that only a diet or an allergy removes, and that one
/// swap turns into a dish every choice allows, best first, as the changed dish and its swap.
///
/// Each swap is applied alone. A caller that needs a few dishes takes them, and only those are
/// worked out.
pub fn swapped<'a>(
    candidates: &'a Candidates<'a>,
    request: &Request,
) -> impl Iterator<Item = (Recipe, &'a Swap)> {
    let asked = budget(request)
        .into_iter()
        .chain([Rule::Refused, Rule::Meal])
        .collect_vec();
    let catalogue = candidates.catalogue;
    let swapped = move |recipe: &Recipe, swap: &Swap| {
        let held = *swap.dishes.get(&recipe.recipe)?;
        let ingredients =
            recipe
                .ingredients
                .iter()
                .map(|place| match swap.replaced.contains(place) {
                    true => swap.substitute,
                    false => *place,
                });
        (candidates.verdict(held) == Verdict::Allowed).then(|| Recipe {
            held,
            ingredients: ingredients.sorted_unstable().dedup().collect(),
            ..recipe.clone()
        })
    };
    let costs = costs(candidates, request);
    izip!(&catalogue.recipes, &candidates.missed)
        .filter(|(recipe, _)| {
            candidates.verdict(recipe.held) == Verdict::Forbidden
                && keeps(Verdict::Allowed, &asked, costs(recipe))
        })
        .sorted_by_key(|&(recipe, missed)| (missed, recipe.recipe))
        .flat_map(move |(recipe, _)| {
            let swaps = catalogue.swaps.iter();
            swaps.filter_map(move |swap| Some((swapped(recipe, swap)?, swap)))
        })
}
