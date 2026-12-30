//! Retrieval: every dish of the catalogue becomes a candidate, with what one portion of it costs
//! the person who asks.
//!
//! The catalogue is small enough to score whole, so no dish is dropped here. No rating is read
//! either, so every re-ranking of a request reuses its candidates.

use filtering::{Candidate, Choice, Verdict, meet, portion_kcal};
use itertools::{Itertools, izip};
use scoring::{FULL, Features, Weights, Wish, missed, points, share};

use crate::catalogue::{Catalogue, Kind, Recipe};
use crate::domain::{Request, Weight};
use crate::pipeline::Pipeline;

/// The candidates of one request. The lists by dish have one entry per dish, in recipe order.
#[derive(Debug, Clone)]
pub struct Candidates<'a> {
    pub catalogue: &'a Catalogue,
    /// The requested diets and allergies, in name order.
    pub choices: Vec<Choice>,
    /// What the choices make of each entry of [`Catalogue::held`].
    judged: Vec<Verdict>,
    /// Whether the pantry covers each entry of [`Catalogue::ingredients`].
    owned: Vec<bool>,
    /// What each portion costs, before any rating or criticism counts.
    pub costs: Vec<Candidate>,
    /// What each dish gives; taste and novelty are nothing until the ratings are read.
    pub features: Vec<Features>,
    /// How much food about to spoil each dish uses up, as a share of [`FULL`]: one that would
    /// spoil by tomorrow is all of it, one that keeps ten days a tenth.
    pub rescues: Vec<u32>,
    /// The points each dish misses besides those for taste.
    pub missed: Vec<u64>,
    /// The person's weights as shares of the largest.
    pub weights: Weights,
}

impl<'a> Candidates<'a> {
    /// Works out everything about the dishes that the request decides without its ratings. A
    /// criticised dish must exist.
    pub fn new(pipeline: &'a Pipeline, request: &Request) -> Self {
        let catalogue = &pipeline.catalogue;
        // "Like this, but ..." asks for the same kind of dish, whatever the meal.
        let criticised = request.critique.map(|critique| critique.recipe);
        let criticised = criticised.map(|dish| catalogue.recipes[dish as usize].kind);
        let of_meal = |kind: Kind| match (criticised, request.meal) {
            (Some(criticised), _) => kind == criticised,
            (None, Some(meal)) => pipeline.day.meals.of(meal).kinds.contains(&kind),
            (None, None) => true,
        };
        // Rounding up never lets a portion pass a limit it exceeds.
        let costs = catalogue
            .recipes
            .iter()
            .map(|recipe| Candidate {
                kcal: portion_kcal(
                    recipe.kcal.ceil() as u32,
                    recipe.grams(request).ceil() as u32,
                ),
                minutes: recipe.whole_minutes(),
                refused: false,
                of_meal: of_meal(recipe.kind),
                lowered: None,
            })
            .collect_vec();
        let given = request.weights;
        let given = [
            given.nutrition,
            given.effort,
            given.pantry,
            given.taste,
            given.novelty,
        ]
        .map(Weight::into_inner);
        let largest = given.into_iter().fold(f32::MIN_POSITIVE, f32::max);
        let [nutrition, effort, pantry, taste, novelty] =
            given.map(|weight| share(weight / largest));
        let weights = Weights {
            nutrition,
            effort,
            pantry,
            taste,
            novelty,
        };
        let choices = Choice::ALL.into_iter();
        let choices = choices
            .filter(|choice| request.limits.contains(choice))
            .collect_vec();
        let ingredients = catalogue.ingredients.iter();
        let owned = ingredients
            .map(|ingredient| {
                let mut kinds = ingredient.kinds.iter();
                kinds.any(|kind| request.pantry.contains_key(kind))
            })
            .collect_vec();
        // The verdicts of single choices met one after the other are the verdict of all of them.
        let anything = vec![Verdict::Allowed; catalogue.held.len()];
        let judged = choices.iter().fold(anything, |judged, choice| {
            let verdicts = izip!(judged, &catalogue.verdicts[choice]);
            verdicts.map(|(so_far, &next)| meet(so_far, next)).collect()
        });
        let saved = saved(pipeline, request);
        let features = features(pipeline, &owned, &saved, &costs, request);
        let rest = weights.without_taste();
        let missed = features.iter().map(|features| missed(rest, *features));
        Self {
            catalogue,
            judged,
            missed: missed.collect(),
            rescues: saved.into_iter().map(share).collect(),
            features,
            choices,
            owned,
            costs,
            weights,
        }
    }

    /// What the person's choices make of a dish that holds entry `held` of the catalogue's list.
    pub(crate) fn verdict(&self, held: u32) -> Verdict {
        self.judged[held as usize]
    }

    /// Whether the pantry covers the ingredient at `place`.
    pub(crate) fn owns(&self, place: u32) -> bool {
        self.owned[place as usize]
    }
}

/// The part of a food that a day without cooking wastes: all of it on its last day, a tenth when
/// ten days are left.
fn wasted(pipeline: &Pipeline, food: &str, days: u32) -> f32 {
    let left = pipeline.catalogue.days_left(food, days);
    let left = left.filter(|left| *left >= 0);
    let left = left.unwrap_or(i64::from(pipeline.config.keeps_long));
    1.0 / left.max(1) as f32
}

/// What each dish keeps from being wasted, summed over the foods of the pantry it uses.
fn saved(pipeline: &Pipeline, request: &Request) -> Vec<f32> {
    let catalogue = &pipeline.catalogue;
    let mut saved = vec![0.0; catalogue.recipes.len()];
    request.pantry.iter().for_each(|(food, &days)| {
        let wasted = wasted(pipeline, food, days);
        let ingredients = catalogue.ingredients.iter();
        ingredients
            .filter(|ingredient| ingredient.kinds.contains(food))
            .flat_map(|ingredient| &ingredient.dishes)
            .unique()
            .for_each(|&dish| saved[dish as usize] += wasted);
    });
    saved
}

/// The goals of every candidate. A measure without a target of its own is met by how low it is
/// among all candidates, whatever filtering removes.
fn features(
    pipeline: &Pipeline,
    owned: &[bool],
    saved: &[f32],
    costs: &[Candidate],
    request: &Request,
) -> Vec<Features> {
    let catalogue = &pipeline.catalogue;
    let energy = |cost: &Candidate| cost.kcal.try_into().unwrap_or(u32::MAX);
    let kcal = costs.iter().map(energy).minmax().into_option();
    let (kcal_low, kcal_high) = kcal.unwrap_or_default();
    let targets = pipeline.day.targets(request);
    let each = FULL / (1 + targets.macros.iter().flatten().count() as u32);
    let foods = request.pantry.iter();
    let at_risk: f32 = foods
        .map(|(food, &days)| wasted(pipeline, food, days))
        .sum();
    // How many of its ingredients the pantry covers, for each dish.
    let mut have = vec![0; catalogue.recipes.len()];
    izip!(&catalogue.ingredients, owned)
        .filter(|(_, owned)| **owned)
        .flat_map(|(ingredient, _)| &ingredient.dishes)
        .for_each(|&dish| have[dish as usize] += 1);

    let features = |(recipe, cost, have, saved): (&Recipe, &Candidate, u32, &f32)| {
        let kcal = energy(cost);
        let kcal = targets
            .kcal
            .map_or(Wish::low(each, kcal, kcal_low, kcal_high), |target| {
                Wish::near(each, kcal, target as u32)
            });
        // Milligrams, so that a fraction of a gram counts.
        let per_100 = [recipe.protein, recipe.carbohydrates, recipe.fat];
        let near = izip!(targets.macros, per_100).filter_map(|(target, amount)| {
            let amount = amount * recipe.grams(request) * 10.0;
            Some(Wish::near(each, amount as u32, (target? * 1000.0) as u32))
        });
        // The harmonic mean of how much of the dish is at home and how much of the waste it saves,
        // so a dish needs both: it uses the chicken, and it leaves little to buy.
        let at_home = have as f32 / recipe.ingredients.len().max(1) as f32;
        let saves = saved / at_risk.max(f32::MIN_POSITIVE);
        let both = (at_home + saves).max(f32::MIN_POSITIVE);
        Features {
            nutrition: std::iter::once(kcal).chain(near).map(points).sum(),
            effort: recipe.effort,
            pantry: share(2.0 * at_home * saves / both),
            ..Features::default()
        }
    };
    izip!(&catalogue.recipes, costs, have, saved)
        .map(features)
        .collect()
}
