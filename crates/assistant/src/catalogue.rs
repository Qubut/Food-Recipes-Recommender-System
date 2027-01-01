//! The dishes a request chooses from.
//!
//! What many dishes share is stored once and named by number: an ingredient, and the food classes
//! a dish holds. A request therefore decides about each ingredient and each such set of classes
//! once, and a dish only looks the decision up.

use std::collections::{BTreeMap, BTreeSet};

use derive_more::{Deref, Display};
use filtering::{Choice, Dish as Held, Verdict};
use serde::{Deserialize, Serialize};
use snafu::{OptionExt, Snafu};

use crate::api::Serving;
use crate::domain::Request;

/// The request names a dish that does not exist.
#[derive(Debug, Snafu)]
#[snafu(display("there is no dish number {recipe}"), visibility(pub(crate)))]
pub struct UnknownDish {
    pub recipe: u32,
}

/// What a dish is served as, which decides the meals it is offered for.
#[derive(
    Debug, Display, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
#[display(rename_all = "lowercase")]
pub enum Kind {
    Main,
    Soup,
    Salad,
    Side,
    Bread,
    Breakfast,
    Snack,
    Dessert,
    Drink,
    /// Sauces, dressings, marinades and spreads. No meal offers them.
    Sauce,
}

/// What the recipe table says about one dish. Nutrition is per 100 g.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// The dish's number, which is its place in the catalogue.
    pub recipe: u32,
    pub name: String,
    pub kind: Kind,
    pub slug: String,
    pub kcal: f32,
    pub protein: f32,
    pub carbohydrates: f32,
    pub fat: f32,
    pub minutes: Option<f32>,
    pub steps: u32,
    /// Grams of the dish's own serving.
    pub serving: f32,
    pub serving_source: Serving,
}

/// One dish, with everything about it that holds for all requests worked out.
#[derive(Debug, Clone, Deref, Serialize, Deserialize)]
pub struct Recipe {
    #[deref]
    pub entry: Entry,
    /// How little work it is, as a share of [`scoring::FULL`]: half for its minutes and half for
    /// its steps, each judged among all dishes.
    pub effort: u32,
    /// Places in [`Catalogue::ingredients`], each once and in order.
    pub ingredients: Vec<u32>,
    /// Place in [`Catalogue::held`].
    pub held: u32,
}

impl Entry {
    /// Grams this dish is eaten at: the requested portion, or its own serving.
    pub fn grams(&self, request: &Request) -> f32 {
        request
            .portion
            .map_or(self.serving, |portion| portion.into_inner())
    }

    /// Whole minutes to cook, rounded up so that a dish never passes a limit it exceeds.
    pub fn whole_minutes(&self) -> Option<u32> {
        self.minutes.map(|minutes| minutes.ceil() as u32)
    }
}

/// An ingredient by its canonical name, and the dishes that use it, by number.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ingredient {
    pub name: String,
    /// What a person who has it at home may call it: the name itself, or a shorter end of it that
    /// is the same food. "Long grain rice" is a "rice", but "peanut butter" is no "butter".
    pub kinds: BTreeSet<String>,
    pub dishes: Vec<u32>,
}

/// An ingredient, what may replace it, and what the dishes that use it hold afterwards.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Swap {
    pub from: String,
    pub to: String,
    /// The ingredients it takes out of a dish, by number.
    pub replaced: BTreeSet<u32>,
    /// The ingredient it puts in, by number.
    pub substitute: u32,
    /// For each dish that uses `from`, the place in [`Catalogue::held`] of what the changed dish
    /// holds, read from its changed texts.
    pub dishes: BTreeMap<u32, u32>,
}

/// Every dish, with what holds for all requests.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalogue {
    /// Recipe number `n` is the `n`th dish.
    pub recipes: Vec<Recipe>,
    /// Every ingredient a dish uses or a swap puts in, in name order.
    pub ingredients: Vec<Ingredient>,
    /// The distinct sets of classes a dish can hold.
    pub held: Vec<Held>,
    /// What each choice makes of each entry of `held`. Working it out reads every class of every
    /// set, which is too slow to repeat for a request.
    pub verdicts: BTreeMap<Choice, Vec<Verdict>>,
    pub swaps: Vec<Swap>,
    /// Days a food keeps from the day it is bought, by every name a pantry may give it. A food the
    /// storage table does not know has no entry.
    pub keeps: BTreeMap<String, u32>,
    /// The lowercase name of every dish, one a line, for the search.
    pub names: String,
}

impl Catalogue {
    /// The dish with a number that came from outside, which may name no dish at all.
    pub fn recipe(&self, recipe: u32) -> Result<&Recipe, UnknownDish> {
        self.recipes
            .get(recipe as usize)
            .context(UnknownDishSnafu { recipe })
    }

    /// Days until a food that has been at home for `days` spoils, below zero once it is past its
    /// time. `None` when nobody knows how long it keeps.
    pub fn days_left(&self, food: &str, days: u32) -> Option<i64> {
        let keeps = self.keeps.get(food)?;
        Some(i64::from(*keeps) - i64::from(days))
    }

    /// The ingredients of a dish, in name order.
    pub fn ingredients(&self, recipe: &Recipe) -> impl Iterator<Item = &Ingredient> {
        let places = recipe.ingredients.iter();
        places.map(|&place| &self.ingredients[place as usize])
    }
}

/// The canonical name of an ingredient, by its lowercase name. A name without an entry stands for
/// itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Aliases(pub BTreeMap<String, String>);

impl Aliases {
    /// The name under which the dishes know what a person typed, whatever its case or spacing.
    pub fn canonical(&self, ingredient: &str) -> String {
        let name = ingredient.trim().to_lowercase();
        self.0.get(&name).cloned().unwrap_or(name)
    }

    /// The canonical names of a whole list. Two names for one ingredient count once.
    pub fn canonical_all<'a>(
        &self,
        ingredients: impl IntoIterator<Item = &'a String>,
    ) -> BTreeSet<String> {
        let names = ingredients.into_iter();
        names.map(|ingredient| self.canonical(ingredient)).collect()
    }
}
