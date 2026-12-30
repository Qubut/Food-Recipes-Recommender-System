//! What the assistant answers. The web client is generated from these types, so a field
//! changed here fails the client's type check instead of a page at run time.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::domain::{Grams, Kcal, Weights};

/// Which model ordered the dishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TasteSource {
    /// Ratings of people who rate alike.
    Learned,
    /// Ingredients of the rated or criticised dishes.
    Ingredients,
    /// Nothing rated yet, so taste adds nothing.
    None,
}

/// Where the grams of a dish come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Serving {
    /// The crawl's nutrition for this dish agrees with the course's values per 100 g.
    Measured,
    /// Estimated from the most similar measured dishes.
    Similar,
    /// The person asked for this portion.
    Chosen,
}

/// A food of the pantry, by the name the person gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Stock {
    pub name: String,
    /// Days until it spoils; zero is its last day, and below zero it is past its time. Absent when
    /// nobody knows how long it keeps.
    pub days_left: Option<i64>,
}

/// A suggested dish. Amounts are for `grams`; an unknown duration stays unknown.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Dish {
    pub recipe: u32,
    pub name: String,
    pub url: String,
    pub grams: f32,
    pub serving: Serving,
    pub portion_kcal: f32,
    pub protein: f32,
    pub carbohydrates: f32,
    pub fat: f32,
    pub minutes: Option<f32>,
    pub steps: u32,
    /// Ingredients the person already has.
    pub uses: Vec<String>,
    /// Ingredients still to buy.
    pub missing: Vec<String>,
    /// The foods of the pantry it uses, the ones that spoil first in front.
    pub stock: Vec<Stock>,
    /// Food classes the ingredient list cannot settle for the person's diets: the dish is
    /// shown, and the person checks the label for these.
    #[serde(default)]
    pub check_label: Vec<String>,
    /// Why this dish, in one sentence, from the stage that decided it.
    pub reason: String,
}

/// How a request that matched nothing was relaxed. A diet or an allergy never is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RelaxationKind {
    /// One ingredient is replaced.
    Swap,
    /// The time or energy limit is exceeded by the least amount.
    Thresholds,
}

/// The dishes closest to a request that nothing matched, and what was relaxed to reach them.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Relaxation {
    pub kind: RelaxationKind,
    pub message: String,
    pub dishes: Vec<Dish>,
}

/// Answer to a request. `relaxation` is present only when `dishes` is empty.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Answer {
    pub source: TasteSource,
    /// The whole pantry, the foods that spoil first in front.
    pub pantry: Vec<Stock>,
    pub dishes: Vec<Dish>,
    pub relaxation: Option<Relaxation>,
}

/// One line of the shopping list with the dishes that need it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Purchase {
    pub ingredient: String,
    pub dishes: Vec<String>,
}

/// Dishes for the coming days that share ingredients, and what is left to buy.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Plan {
    pub dishes: Vec<Dish>,
    pub shopping: Vec<Purchase>,
}

/// A recipe found by name, for logging a meal. Nutrition is per 100 g; `grams` is the
/// dish's own serving, which a logged meal can replace with its explicit portion.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Found {
    pub recipe: u32,
    pub name: String,
    pub kcal: f32,
    pub protein: f32,
    pub carbohydrates: f32,
    pub fat: f32,
    pub minutes: Option<f32>,
    pub grams: f32,
}

/// Values a page starts from until the person changes them.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    /// Portion of a logged meal.
    pub portion: Grams,
    pub kcal_per_day: Kcal,
    pub protein_per_day: Grams,
    pub carbohydrates_per_day: Grams,
    pub fat_per_day: Grams,
    pub weights: Weights,
    /// Clock hours of the meals, so a page can say which meal it is now.
    pub meal_hours: MealHours,
}

/// A half-open range of clock hours: `from` is included, `to` is not.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HourRange {
    pub from: u8,
    pub to: u8,
}

/// The clock hours of breakfast, lunch and dinner. Any other hour is a snack.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MealHours {
    pub breakfast: HourRange,
    pub lunch: HourRange,
    pub dinner: HourRange,
}

/// Why a request was refused, in a sentence that can be shown as it is.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Problem {
    pub error: String,
}

/// A step of the ranking, in the order the steps run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StageName {
    /// Every dish of the catalogue, as a candidate.
    Retrieval,
    /// Dishes that no diet or allergy forbids, that suit the meal and fit the energy and time
    /// left, and that the person neither disliked nor asked to improve on.
    Filtering,
    /// The best of those by score.
    Scoring,
    /// The list, picked from the best for variety.
    Ordering,
}

/// A diet or allergy a person can choose, with the choices it relates to.
///
/// `contains` lists the choices that this one already applies: it never gives a dish a better
/// verdict than they do. `unchecked` lists what an ingredient list cannot show.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LimitView {
    pub name: String,
    /// Food classes this limit forbids.
    pub forbidden: Vec<String>,
    /// Sets of classes that this limit forbids only when a dish has all of them.
    pub forbidden_together: Vec<Vec<String>>,
    /// Classes forbidden only by their source: a dish with one is kept and marked "check the
    /// label".
    pub by_source: Vec<String>,
    /// Limits that this limit already applies.
    pub contains: Vec<String>,
    /// Limits that already apply this limit.
    pub contained_in: Vec<String>,
    /// Rules that an ingredient list cannot show, in plain words.
    pub unchecked: Vec<String>,
}

/// Dishes one rule of the filtering stage removes: those it removes at all, and those nothing
/// else removes. The rule is a requested diet or allergy, or `energy`, `time`, `refused`,
/// `meal` or `critique`.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Removal {
    pub rule: String,
    pub removed_any: u32,
    pub removed_only: u32,
}

/// How many dishes one step left.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct Stage {
    pub name: StageName,
    pub dishes: u32,
}

/// How a request was decided: what each step left, and what each rule of the filtering stage
/// removes.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Trace {
    pub source: TasteSource,
    pub stages: Vec<Stage>,
    pub removed: Vec<Removal>,
}
