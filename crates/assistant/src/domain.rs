//! What a person may ask for. Ranges are checked as the request is parsed, so the
//! stages never meet a negative weight or a six-star rating.

use std::collections::{BTreeMap, BTreeSet};

use derive_more::Display;
use enum_map::Enum;
use filtering::Choice;
use nutype::nutype;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Cooking time limit.
#[nutype(
    validate(finite, greater = 0.0),
    derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize),
    derive_unchecked(ToSchema)
)]
pub struct Minutes(f32);

/// Energy left for the day. Zero is valid: the day's budget may be used up.
#[nutype(
    validate(finite, greater_or_equal = 0.0),
    derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize),
    derive_unchecked(ToSchema)
)]
pub struct Kcal(f32);

/// Size of one eaten portion.
#[nutype(
    validate(finite, greater = 0.0),
    derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize),
    derive_unchecked(ToSchema)
)]
pub struct Grams(f32);

/// Rating on the portal's five-star scale.
#[nutype(
    validate(greater_or_equal = 1, less_or_equal = 5),
    derive(
        Debug,
        Clone,
        Copy,
        PartialEq,
        Eq,
        PartialOrd,
        Ord,
        Serialize,
        Deserialize
    ),
    derive_unchecked(ToSchema)
)]
pub struct Stars(u8);

/// How much one wish counts. Only ratios between weights affect a ranking.
#[nutype(
    validate(finite, greater_or_equal = 0.0),
    derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize),
    derive_unchecked(ToSchema)
)]
pub struct Weight(f32);

/// The wishes a person may trade against each other.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Weights {
    pub taste: Weight,
    pub nutrition: Weight,
    pub effort: Weight,
    pub pantry: Weight,
    /// How unlike each dish should be to those the person knows, and to the others on the list.
    pub novelty: Weight,
}

/// One dish the person has rated. `recipe` is a row number of the recipe table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Verdict {
    pub recipe: u32,
    pub stars: Stars,
}

/// Stars from which a rating is a like, for every model, the evaluation and the reasons.
pub const LIKED_FROM: u8 = 4;

/// Stars up to which a rating is a dislike, which keeps the dish off every later list.
pub const DISLIKED_TO: u8 = 2;

impl Verdict {
    /// The dish, when the person liked it.
    pub fn liked(&self) -> Option<u32> {
        (self.stars.into_inner() >= LIKED_FROM).then_some(self.recipe)
    }

    /// The dish, when the person disliked it.
    pub fn disliked(&self) -> Option<u32> {
        (self.stars.into_inner() <= DISLIKED_TO).then_some(self.recipe)
    }
}

/// A dish the person knows, and how many days ago they last ate or rated it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Eaten {
    pub recipe: u32,
    pub days: u32,
}

/// In which respect the next dishes should beat the criticised one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Quicker,
    Lighter,
    LessFat,
}

/// "Like this, but ...": asks for dishes near `recipe` that are strictly better in `change`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Critique {
    pub recipe: u32,
    pub change: Change,
}

/// What is left of the day's energy and macronutrients. Each macronutrient is optional.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Left {
    pub kcal: Kcal,
    pub protein: Option<Grams>,
    pub carbohydrates: Option<Grams>,
    pub fat: Option<Grams>,
}

/// Which meal of the day the energy and macronutrients are for.
///
/// The nutrition measure aims at this meal's share of the day's allowance, capped by what is
/// left of the day. The meal also decides which kinds of dishes are offered.
#[derive(Debug, Display, Enum, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[display(rename_all = "lowercase")]
pub enum MealTime {
    Breakfast,
    Lunch,
    Dinner,
    Snack,
    Dessert,
    Drink,
}

/// One question to the assistant. Limits are absolute; thresholds may be relaxed.
///
/// An absent `portion` means each dish's own serving; a present one applies to every dish.
/// An absent `meal` aims the nutrition measure at what is left of the day and offers every kind
/// of dish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Diets and allergies, by the names `GET /api/limits` lists.
    #[serde(default)]
    #[schema(value_type = BTreeSet<String>)]
    pub limits: BTreeSet<Choice>,
    /// What is at home, with how many days it has been there. The days decide what a dish should
    /// use up first.
    #[serde(default)]
    pub pantry: BTreeMap<String, u32>,
    pub left: Option<Left>,
    pub max_minutes: Option<Minutes>,
    pub portion: Option<Grams>,
    pub weights: Weights,
    /// Dishes the person rated, latest first. The taste model reads only the first
    /// `history` liked ones, so the order decides which ratings count.
    #[serde(default)]
    pub verdicts: Vec<Verdict>,
    /// Dishes the person knows. One eaten lately gives way to others and comes back with time;
    /// only a dislike keeps a dish off the list.
    #[serde(default)]
    pub eaten: Vec<Eaten>,
    pub critique: Option<Critique>,
    #[serde(default)]
    pub meal: Option<MealTime>,
    /// The person's daily energy, which the meal share is taken from. Absent means the
    /// server's default daily energy.
    #[serde(default)]
    pub day_kcal: Option<Kcal>,
}

impl Request {
    /// The dishes the person knows. A criticised one is left out, since the person asks for dishes
    /// like it.
    pub fn known(&self) -> impl Iterator<Item = Eaten> {
        let criticised = self.critique.map(|critique| critique.recipe);
        let eaten = self.eaten.iter().copied();
        eaten.filter(move |dish| Some(dish.recipe) != criticised)
    }

    /// The dishes the person does not want: those they disliked and the one they criticised.
    pub fn refused(&self) -> impl Iterator<Item = u32> {
        let disliked = self.verdicts.iter().filter_map(Verdict::disliked);
        disliked.chain(self.critique.map(|critique| critique.recipe))
    }

    /// Every dish the request names.
    pub fn named(&self) -> impl Iterator<Item = u32> {
        let rated = self.verdicts.iter().map(|verdict| verdict.recipe);
        let eaten = self.eaten.iter().map(|dish| dish.recipe);
        let criticised = self.critique.map(|critique| critique.recipe);
        rated.chain(eaten).chain(criticised)
    }
}
