//! What is known about each food: how long it keeps, which shorter names it goes by, and where the
//! knowledge tables are wrong about what it holds.
//!
//! The ranking puts food first that would spoil, so it needs to know that chicken keeps two days
//! and rice keeps years. The times are those of the FoodKeeper table of the US Department of
//! Agriculture; the food table says which of its entries means each ingredient.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use filtering::Class;
use ingredients::{Fact, Status, folded};
use itertools::Itertools;
use polars::lazy::dsl::max_horizontal;
use polars::prelude::{DataType, NULL, PolarsResult, coalesce, col, lit, when};
use serde::Deserialize;

use crate::data::csv;
use crate::rules::rows;

/// Where the tables are and how a storage time is written.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoodsConfig {
    /// One row for each ingredient of the recipes.
    pub table: PathBuf,
    /// The FoodKeeper table, whose rows the food table counts from 1.
    pub times: PathBuf,
    /// The ways of storing unopened food. The one it keeps longest in counts.
    pub unopened: Vec<String>,
    /// The ways that count, in this order, for food without a time unopened.
    pub otherwise: Vec<String>,
    /// The ways that count, in this order, for food bought frozen.
    pub freezer: Vec<String>,
    /// Days of each unit, by the start of its lowercase name.
    pub days: BTreeMap<String, f32>,
}

/// The food table, ready to be asked about an ingredient.
#[derive(Debug, Clone)]
pub struct Foods {
    days: HashMap<String, u32>,
    /// Every other name that stands for the same food, both the shorter and the longer ones.
    same: HashMap<String, BTreeSet<String>>,
    /// Another name to look an ingredient up by, for a name that is also a cooking word.
    reads: HashMap<String, String>,
    /// What the knowledge tables miss.
    holds: Vec<Fact>,
    /// Folded phrases with a class they do not hold.
    lacks: BTreeSet<(String, Class)>,
}

impl Foods {
    /// Reads both tables. A class nobody knows stops the load.
    pub fn load(config: &FoodsConfig) -> PolarsResult<Self> {
        #[derive(Deserialize)]
        struct Row {
            name: String,
            days: Option<f32>,
            same: Option<Vec<String>>,
            reads: Option<String>,
            holds: Option<Vec<Class>>,
            may: Option<Vec<Class>>,
            lacks: Option<Vec<Class>>,
        }
        let days = |storage: &String| {
            let most = col(format!("{storage}_Max")).cast(DataType::Float32);
            let unit = col(format!("{storage}_Metric")).str().to_lowercase();
            let units = config.days.iter().map(|(name, days)| {
                when(unit.clone().str().starts_with(lit(name.as_str())))
                    .then(most.clone() * lit(*days))
                    .otherwise(lit(NULL))
            });
            coalesce(&units.collect_vec())
        };
        let each = |storage: &[String]| storage.iter().map(days).collect_vec();
        let frozen = col("kept").eq(lit("freezer"));
        let frozen = when(frozen).then(coalesce(&each(&config.freezer)));
        let listed = |column: &str| col(column).str().split(lit(",")).alias(column);
        let table = csv(&config.table)?
            .left_join(
                csv(&config.times)?.with_row_index("row", Some(1)),
                col("entry").cast(DataType::UInt32),
                col("row"),
            )
            .select([
                col("name"),
                coalesce(&[
                    frozen.otherwise(lit(NULL)),
                    max_horizontal(each(&config.unopened))?,
                    coalesce(&each(&config.otherwise)),
                ])
                .alias("days"),
                listed("same"),
                col("reads"),
                listed("holds"),
                listed("may"),
                listed("lacks"),
            ])
            .collect()?;
        let foods: Vec<Row> = rows(&table)?;
        let pairs = |food: &Row| {
            let others = food.same.iter().flatten();
            let pairs = others.flat_map(|other| {
                let (name, other) = (food.name.clone(), other.clone());
                [(name.clone(), other.clone()), (other, name)]
            });
            pairs.collect_vec()
        };
        let lacks = |food: &Row| {
            let phrase = folded(&food.name);
            let classes = food.lacks.iter().flatten();
            classes.map(|&class| (phrase.clone(), class)).collect_vec()
        };
        let holds = |food: &Row| {
            let phrase = folded(&food.name);
            let stated = [
                (&food.holds, Status::Contained),
                (&food.may, Status::Possible),
            ];
            let facts = stated.into_iter().flat_map(|(classes, status)| {
                let classes = classes.iter().flatten();
                classes.map(move |&class| (class, status))
            });
            let fact = |(class, status)| Fact {
                phrase: phrase.clone(),
                class,
                status,
            };
            facts.map(fact).collect_vec()
        };
        let reads = |food: &Row| Some((food.name.clone(), food.reads.clone()?));
        Ok(Self {
            reads: foods.iter().filter_map(reads).collect(),
            same: foods.iter().flat_map(pairs).into_grouping_map().collect(),
            holds: foods.iter().flat_map(holds).collect(),
            lacks: foods.iter().flat_map(lacks).collect(),
            days: foods
                .into_iter()
                .filter_map(|food| Some((food.name, food.days?.ceil() as u32)))
                .collect(),
        })
    }

    /// Days the food keeps from the day it is bought, or `None` when nobody says.
    pub fn days(&self, food: &str) -> Option<u32> {
        self.days.get(food).copied()
    }

    /// The names under which the food may be at home: whole milk serves as milk and milk as whole
    /// milk, but sour cream never as cream.
    pub fn names(&self, food: &str) -> BTreeSet<String> {
        let others = self.same.get(food).into_iter().flatten().cloned();
        others.chain([food.to_owned()]).collect()
    }

    /// The name under which the knowledge tables know an ingredient. Toast on an ingredient list is
    /// bread, but "toast the almonds" puts no bread into the dish, so the tables say nothing of the
    /// word itself.
    pub fn read<'a>(&'a self, food: &'a String) -> &'a String {
        self.reads.get(food).unwrap_or(food)
    }

    /// The facts of the knowledge tables, corrected by the food table. Those tables tell many classes
    /// from the words of a name, which finds milk in butter lettuce and no pork in pepperoni.
    pub fn corrected(&self, facts: impl IntoIterator<Item = Fact>) -> impl Iterator<Item = Fact> {
        let right = |fact: &Fact| !self.lacks.contains(&(fact.phrase.clone(), fact.class));
        let facts = facts.into_iter().filter(right);
        facts.chain(self.holds.iter().cloned())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::settings::Settings;

    #[test]
    fn fresh_food_keeps_days_and_preserved_or_frozen_food_far_longer() {
        let settings = Settings::load(Path::new("settings.toml")).unwrap();
        let foods = Foods::load(&settings.knowledge.foods).unwrap();
        let days = |name| foods.days(name);
        assert_eq!(["chicken", "ground beef"].map(days), [Some(2); 2]);
        assert_eq!(["milk", "whole milk"].map(days), [Some(7); 2]);
        assert_eq!(days("salmon fillet"), days("salmon"));
        assert!(days("egg") > days("spinach") && days("rice") > days("egg"));
        assert!(days("dried parsley") > days("parsley"));
        assert!(days("frozen spinach") > days("spinach") && days("ice cream") > Some(30));
        assert_eq!(["ice", "moon dust"].map(days), [None; 2]);
    }

    #[test]
    fn a_longer_name_of_a_food_serves_as_it_and_another_food_does_not() {
        let settings = Settings::load(Path::new("settings.toml")).unwrap();
        let foods = Foods::load(&settings.knowledge.foods).unwrap();
        let serves = |home: &str, wanted: &str| foods.names(wanted).contains(home);
        assert!(serves("whole milk", "milk") && serves("milk", "whole milk"));
        assert!(serves("cheddar cheese", "cheese") && serves("heavy cream", "cream"));
        assert!(!serves("cream", "sour cream") && !serves("cream", "ice cream"));
        assert!(!serves("sour cream", "cream") && !serves("green onion", "onion"));
        assert!(serves("pasta", "spaghetti") && !serves("cheese", "cream cheese"));
    }
}
