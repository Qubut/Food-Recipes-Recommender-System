//! How much energy and macronutrients a dish should give: what is left of the day, or the share
//! of the day that a meal takes; and which kinds of dishes a meal is made of.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::api::Defaults;
use crate::catalogue::Kind;
use crate::domain::{Grams, Kcal, MealTime, Request};

/// What one meal is made of.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meal {
    /// Share of the day's energy and macronutrients the meal aims at.
    pub share: f32,
    /// The kinds of dishes offered for it.
    pub kinds: BTreeSet<Kind>,
}

/// The meals of a day, and what is eaten and drunk between them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meals {
    pub breakfast: Meal,
    pub lunch: Meal,
    pub dinner: Meal,
    pub snack: Meal,
    pub dessert: Meal,
    pub drink: Meal,
}

impl Meals {
    /// What the meal a request names is made of.
    pub fn of(&self, meal: MealTime) -> &Meal {
        match meal {
            MealTime::Breakfast => &self.breakfast,
            MealTime::Lunch => &self.lunch,
            MealTime::Dinner => &self.dinner,
            MealTime::Snack => &self.snack,
            MealTime::Dessert => &self.dessert,
            MealTime::Drink => &self.drink,
        }
    }
}

/// What the nutrition measure aims at. A `None` target is not scored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Targets {
    pub kcal: Option<f32>,
    /// Grams of protein, carbohydrates and fat.
    pub macros: [Option<f32>; 3],
}

/// A day's allowance and how its meals share it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Day {
    /// Values a page starts from until the person changes them, the day's allowance among them.
    pub defaults: Defaults,
    pub meals: Meals,
}

impl Day {
    /// What the nutrition measure aims at for a request. Without a meal it is what is left of
    /// the day; with a meal it is the meal's share of the day, when that is less. Energy has a
    /// target as soon as a meal is named, a macronutrient only when its rest is known.
    pub fn targets(&self, request: &Request) -> Targets {
        let share = request.meal.map(|meal| self.meals.of(meal).share);
        let day = &self.defaults;
        let kcal = request.left.map(|left| left.kcal.into_inner());
        let of_meal = share.map(|share| {
            let day_kcal = request.day_kcal.unwrap_or(day.kcal_per_day);
            Kcal::into_inner(day_kcal) * share
        });
        let left = request.left.map_or([None; 3], |left| {
            [left.protein, left.carbohydrates, left.fat]
        });
        let [protein, carbohydrates, fat] = left;
        Targets {
            kcal: kcal
                .into_iter()
                .chain(of_meal)
                .reduce(f32::min)
                .filter(|kcal| *kcal > 0.0),
            macros: [
                (protein, day.protein_per_day),
                (carbohydrates, day.carbohydrates_per_day),
                (fat, day.fat_per_day),
            ]
            .map(|(left, day)| {
                let left = left.map(Grams::into_inner)?;
                Some(share.map_or(left, |share| left.min(day.into_inner() * share)))
            }),
        }
    }
}
