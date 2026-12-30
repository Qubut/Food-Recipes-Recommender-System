//! What each account entered, and the log of what it did, in the Worker's database. Triggers log
//! each change to a rating or a meal, and the foreign keys remove an account's rows with it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use assistant::api::{Dish, Found};
use assistant::domain::{Grams, Kcal, Minutes, Stars, Weights};
use chrono::{DateTime, NaiveDate, Utc};
use filtering::Choice;
use nutype::nutype;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use worker::{D1Database, query};

use crate::accounts::Account;

/// Name of an ingredient in the pantry, trimmed and kept short enough to show in a list.
#[nutype(
    sanitize(trim),
    validate(len_char_min = 1, len_char_max = 60),
    derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize),
    derive_unchecked(ToSchema)
)]
pub struct Ingredient(String);

/// What a person sets for their searches. `None` means the server default applies.
#[derive(Debug, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    /// What is at home, with the day it was bought. The days decide what is used up first.
    #[schema(value_type = BTreeMap<String, NaiveDate>)]
    pub pantry: BTreeMap<Ingredient, NaiveDate>,
    /// Hard limits the person chose.
    #[schema(value_type = BTreeSet<String>)]
    pub limits: BTreeSet<Choice>,
    pub portion: Option<Grams>,
    pub max_minutes: Option<Minutes>,
    pub target_kcal: Option<Kcal>,
    pub weights: Option<Weights>,
}

/// A dish the person rated. Only the latest rating of each dish is kept.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RatedDish {
    pub recipe: u32,
    pub name: String,
    pub stars: u8,
    pub at: DateTime<Utc>,
}

/// A logged meal: the catalogue dish scaled to the grams eaten, as the server stored it.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Meal {
    pub id: String,
    pub day: NaiveDate,
    pub name: String,
    pub recipe: u32,
    pub grams: f32,
    pub kcal: f32,
    pub protein: f32,
    pub carbohydrates: f32,
    pub fat: f32,
    pub at: DateTime<Utc>,
}

/// A meal to log: the day, the catalogue recipe and the grams eaten. The nutrients are not
/// sent; the server reads them from the catalogue.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MealInput {
    pub day: NaiveDate,
    pub recipe: u32,
    pub grams: Grams,
}

/// Everything one account stored, as the profile page shows it.
#[derive(Debug, Serialize, ToSchema)]
pub struct Profile {
    pub username: String,
    pub preferences: Preferences,
    pub ratings: Vec<RatedDish>,
    pub meals: Vec<Meal>,
}

/// The database that keeps accounts, sessions and everything a person enters.
#[derive(Debug, Clone)]
pub struct Store(pub(crate) Arc<D1Database>);

impl Store {
    /// What the account stored: preferences and the latest ratings and meals. Every page reads
    /// this, and the database allows a number of rows a day, so a long history is not read whole.
    #[worker::send]
    pub async fn profile(&self, account: &Account) -> worker::Result<Profile> {
        #[derive(Deserialize)]
        struct Saved {
            preferences: Option<String>,
        }
        let asked = vec![
            query!(
                &self.0,
                "SELECT preferences FROM account WHERE id = ?",
                &account.id
            )?,
            query!(
                &self.0,
                "SELECT recipe, name, stars, at FROM rating WHERE account = ?
                 ORDER BY at DESC LIMIT 500",
                &account.id
            )?,
            query!(
                &self.0,
                "SELECT id, day, name, recipe, grams, kcal, protein, carbohydrates, fat, at
                 FROM meal WHERE account = ? ORDER BY day DESC, at DESC LIMIT 500",
                &account.id
            )?,
        ];
        let answers = self.0.batch(asked).await?;
        let saved = answers[0].results::<Saved>()?.pop();
        let saved = saved.and_then(|saved| saved.preferences);
        let preferences = saved.map(|saved| serde_json::from_str(&saved)).transpose();
        Ok(Profile {
            username: account.username.clone(),
            preferences: preferences?.unwrap_or_default(),
            ratings: answers[1].results()?,
            meals: answers[2].results()?,
        })
    }

    /// Replaces every preference of the account, pantry and limits included.
    #[worker::send]
    pub async fn set_preferences(
        &self,
        account: &Account,
        preferences: &Preferences,
    ) -> worker::Result<()> {
        let saved = query!(
            &self.0,
            "UPDATE account SET preferences = ? WHERE id = ?",
            &serde_json::to_string(preferences)?,
            &account.id,
        )?;
        saved.run().await?;
        Ok(())
    }

    /// Sets the account's rating of one catalogue dish; a second rating replaces the first.
    #[worker::send]
    pub async fn rate(&self, account: &Account, dish: &Found, stars: Stars) -> worker::Result<()> {
        let rated = query!(
            &self.0,
            "INSERT INTO rating (account, recipe, name, stars, at) VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (account, recipe) DO UPDATE SET name = excluded.name,
                 stars = excluded.stars, at = excluded.at",
            &account.id,
            &dish.recipe,
            &dish.name,
            &stars,
            &Utc::now(),
        )?;
        rated.run().await?;
        Ok(())
    }

    /// Removes the account's rating of one dish. Returns `false` when there was none.
    #[worker::send]
    pub async fn unrate(&self, account: &Account, recipe: u32) -> worker::Result<bool> {
        let removed = query!(
            &self.0,
            "DELETE FROM rating WHERE account = ? AND recipe = ? RETURNING recipe",
            &account.id,
            &recipe,
        )?;
        Ok(removed.first::<u32>(Some("recipe")).await?.is_some())
    }

    /// Logs one meal of a catalogue dish, its nutrients per 100 g scaled to the grams eaten.
    #[worker::send]
    pub async fn log_meal(
        &self,
        account: &Account,
        dish: &Found,
        meal: MealInput,
    ) -> worker::Result<Meal> {
        let logged = query!(
            &self.0,
            "INSERT INTO meal (account, day, name, recipe, at,
                               grams, kcal, protein, carbohydrates, fat)
             VALUES (?1, ?2, ?3, ?4, ?5,
                     ?6, ?6 * ?7 / 100, ?6 * ?8 / 100, ?6 * ?9 / 100, ?6 * ?10 / 100)
             RETURNING id, day, name, recipe, grams, kcal, protein, carbohydrates, fat, at",
            &account.id,
            &meal.day,
            &dish.name,
            &dish.recipe,
            &Utc::now(),
            &meal.grams,
            &dish.kcal,
            &dish.protein,
            &dish.carbohydrates,
            &dish.fat,
        )?;
        let logged = logged.first(None).await?;
        logged.ok_or_else(|| worker::Error::from("the logged meal was not returned"))
    }

    /// Removes one of the account's meals. Returns `false` when it has no meal with this id.
    #[worker::send]
    pub async fn unlog_meal(&self, account: &Account, id: &str) -> worker::Result<bool> {
        let removed = query!(
            &self.0,
            "DELETE FROM meal WHERE account = ? AND id = ? RETURNING id",
            &account.id,
            &id,
        )?;
        Ok(removed.first::<String>(Some("id")).await?.is_some())
    }

    /// Appends one `shown` row per dish of an answer, with its place from one.
    #[worker::send]
    pub async fn record_shown(&self, account: &Account, dishes: &[Dish]) -> worker::Result<()> {
        let recipes: Vec<u32> = dishes.iter().map(|dish| dish.recipe).collect();
        let shown = query!(
            &self.0,
            "INSERT INTO interaction (account, recipe, kind, position, at)
             SELECT ?, value, 'shown', key + 1, ? FROM json_each(?)",
            &account.id,
            &Utc::now(),
            &serde_json::to_string(&recipes)?,
        )?;
        shown.run().await?;
        Ok(())
    }
}
