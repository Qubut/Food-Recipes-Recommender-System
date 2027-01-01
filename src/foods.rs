//! What is known about each food: how long it keeps, which other names it goes by, and where the
//! knowledge tables are wrong about what it holds.
//!
//! The ranking puts food first that would spoil, so it needs to know that chicken keeps two days
//! and rice keeps years. The times are those of the FoodKeeper table of the US Department of
//! Agriculture; the food table says which of its rows means each ingredient.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use filtering::Class;
use ingredients::{Fact, Status, folded};
use itertools::{Itertools, chain, iproduct, izip};
use serde::Deserialize;
use serde_with::formats::CommaSeparator;
use serde_with::{StringWithSeparator, serde_as};

use crate::rules::{RulesError, table};

/// Where the tables are and how a storage time is written.
#[derive(Debug, Clone, Deserialize)]
pub struct FoodsConfig {
    /// One row for each ingredient of the recipes.
    pub table: PathBuf,
    /// The FoodKeeper table, whose rows the food table counts from 1.
    pub times: PathBuf,
    /// The `Category_ID` of every FoodKeeper shelf of meat, poultry and seafood.
    pub animals: BTreeSet<String>,
    /// The ways of storing unopened food. The one it keeps longest in counts.
    pub unopened: Vec<String>,
    /// The ways that count, in this order, for food without a time unopened.
    pub otherwise: Vec<String>,
    /// The ways that count, in this order, for food bought frozen.
    pub freezer: Vec<String>,
    /// Days of each unit, by the start of its lowercase name.
    pub days: BTreeMap<String, f32>,
    /// The FoodData Central table of portions, whose modifiers begin with the unit a food is
    /// counted in, such as a leaf or a clove.
    pub portions: PathBuf,
}

/// Values that share one cell of a table.
type List<T> = StringWithSeparator<CommaSeparator, T>;

/// One row of the food table.
#[serde_as]
#[derive(Debug, Clone, Deserialize)]
struct Food {
    name: String,
    /// The row of the FoodKeeper table that means it.
    entry: Option<usize>,
    kept: Option<Kept>,
    /// Other names of the same food.
    #[serde_as(as = "List<String>")]
    same: Vec<String>,
    /// Another name to look the food up by, when its own is also a cooking word.
    reads: Option<String>,
    /// Classes it holds and classes some products of it hold, where the knowledge tables miss them.
    #[serde_as(as = "List<Class>")]
    holds: Vec<Class>,
    #[serde_as(as = "List<Class>")]
    may: Vec<Class>,
    /// Classes the knowledge tables wrongly give it.
    #[serde_as(as = "List<Class>")]
    lacks: Vec<Class>,
}

/// Where food is sold and stored, when its row of the FoodKeeper table has times for several.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kept {
    Freezer,
}

/// The food table, ready to be asked about an ingredient.
#[derive(Debug, Clone)]
pub struct Foods {
    foods: HashMap<String, Food>,
    days: HashMap<String, u32>,
    /// The title of the FoodKeeper row of each food from an animal: "lamb" for a lamb chop.
    animals: HashMap<String, String>,
    /// Every other name that stands for the same food, both the shorter and the longer ones.
    same: HashMap<String, BTreeSet<String>>,
}

impl Foods {
    /// Reads the tables. A class nobody knows stops the load.
    pub fn load(config: &FoodsConfig) -> Result<Self, RulesError> {
        #[derive(Deserialize)]
        struct Portion {
            modifier: String,
        }
        let foods: Vec<Food> = table(&config.table)?;
        let shelves: Vec<HashMap<String, String>> = table(&config.times)?;
        let shelves: HashMap<usize, _> = izip!(1.., shelves).collect();

        let days = |food: &Food| {
            let shelf = &shelves[&food.entry?];
            let days = |way: &String| {
                let most: f32 = shelf[&format!("{way}_Max")].parse().ok()?;
                let unit = shelf[&format!("{way}_Metric")].to_lowercase();
                let mut units = config.days.iter();
                let (_, days) = units.find(|(name, _)| unit.starts_with(*name))?;
                Some(most * days)
            };
            let first = |ways: &[String]| ways.iter().find_map(days);
            let frozen = food.kept.and_then(|Kept::Freezer| first(&config.freezer));
            let longest = config.unopened.iter().filter_map(days);
            let days = frozen
                .or_else(|| longest.max_by(f32::total_cmp))
                .or_else(|| first(&config.otherwise))?;
            Some((food.name.clone(), days.ceil() as u32))
        };
        let animal = |food: &Food| {
            let shelf = &shelves[&food.entry?];
            let animal = config.animals.contains(&shelf["Category_ID"]);
            animal.then(|| (folded(&food.name), folded(&shelf["Name"])))
        };

        let words = |text: &str| -> BTreeSet<String> {
            let text = folded(text);
            text.split_whitespace().map(str::to_owned).collect()
        };
        let units = table::<Portion>(&config.portions)?.into_iter();
        let units = units.map(|portion| folded(&portion.modifier));
        let units: BTreeSet<String> = units
            .filter_map(|unit| Some(unit.split_whitespace().next()?.to_owned()))
            .collect();
        // Two names of one row of the FoodKeeper table mean the same food in two cases. One adds
        // only the unit the food is counted in, as "garlic clove" does. Or the text of the row has
        // every word of both, and one name holds the other or is the title of the row.
        let linked = |(entry, names): (usize, Vec<&Food>)| {
            let shelf = &shelves[&entry];
            let title = words(&shelf["Name"]);
            let told = &title | &words(&shelf["Name_subtitle"]);
            let counted = |long: &Food, short: &Food| {
                let unit = long.name.strip_prefix(&short.name);
                let unit = unit.and_then(|unit| unit.strip_prefix(' '));
                let unit = unit.filter(|unit| units.contains(&folded(unit)));
                unit.is_some_and(|unit| names.iter().all(|food| food.name != unit))
            };
            let described = |long: &Food, short: &Food| {
                let (long, short) = (words(&long.name), words(&short.name));
                let titled = short == title && !short.is_disjoint(&long);
                (&long | &short).is_subset(&told) && (short.is_subset(&long) || titled)
            };
            iproduct!(&names, &names)
                .filter(|(long, short)| long.name != short.name)
                .filter(|(long, short)| counted(long, short) || described(long, short))
                .flat_map(|(long, short)| {
                    let others = chain!([&short.name], &short.same);
                    others.map(|other| (long.name.clone(), other.clone()))
                })
                .collect_vec()
        };
        let rows = foods.iter().filter_map(|food| Some((food.entry?, food)));
        let linked = rows.into_group_map().into_iter().flat_map(linked);
        let listed = foods.iter().flat_map(|food| {
            let others = food.same.iter();
            others.map(|other| (food.name.clone(), other.clone()))
        });
        let same = chain!(listed, linked)
            .flat_map(|(name, other)| [(name.clone(), other.clone()), (other, name)])
            .into_grouping_map()
            .collect();
        Ok(Self {
            days: foods.iter().filter_map(days).collect(),
            animals: foods.iter().filter_map(animal).collect(),
            same,
            foods: foods
                .into_iter()
                .map(|food| (food.name.clone(), food))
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

    /// The foods an entry of an ingredient list names: "salt and pepper" is two, because it has no
    /// row of its own in the FoodKeeper table and both of its halves have one.
    pub fn parts<'a>(&self, entry: &'a str) -> Vec<&'a str> {
        let stored = |name: &str| {
            self.foods
                .get(name)
                .is_some_and(|food| food.entry.is_some())
        };
        let parts = entry.split(" and ").collect_vec();
        match !stored(entry) && parts.iter().all(|part| stored(part)) {
            true => parts,
            false => vec![entry],
        }
    }

    /// The name under which the knowledge tables know an ingredient. Toast on an ingredient list is
    /// bread, but "toast the almonds" puts no bread into the dish, so the tables say nothing of the
    /// word itself.
    pub fn read<'a>(&'a self, food: &'a String) -> &'a String {
        let read = self.foods.get(food).and_then(|food| food.reads.as_ref());
        read.unwrap_or(food)
    }

    /// The facts of the knowledge tables, corrected by the food table. Those tables tell many classes
    /// from the words of a name, which finds milk in butter lettuce and no pork in pepperoni.
    /// `known` are the names those tables judge, also where they find nothing in a name.
    pub fn corrected(
        &self,
        known: &BTreeSet<String>,
        facts: impl IntoIterator<Item = Fact>,
    ) -> impl Iterator<Item = Fact> {
        let foods = self.foods.values().map(|food| (folded(&food.name), food));
        let lacks = foods.clone().flat_map(|(phrase, food)| {
            let classes = food.lacks.iter();
            classes.map(move |&class| (phrase.clone(), class))
        });
        let lacks: BTreeSet<(String, Class)> = lacks.collect();
        let stated = foods.flat_map(|(phrase, food)| {
            let holds = food.holds.iter().map(|class| (class, Status::Contained));
            let may = food.may.iter().map(|class| (class, Status::Possible));
            holds.chain(may).map(move |(&class, status)| Fact {
                phrase: phrase.clone(),
                class,
                status,
            })
        });
        let facts = facts.into_iter();
        let right = facts.filter(move |fact| !lacks.contains(&(fact.phrase.clone(), fact.class)));
        let facts = right
            .chain(stated)
            .into_grouping_map_by(|fact| fact.phrase.clone())
            .collect::<Vec<_>>();
        // Food from an animal that the tables know but say nothing about holds what its shelf sells.
        let silent = self.animals.iter();
        let silent = silent.filter(|(food, _)| known.contains(*food) && !facts.contains_key(*food));
        let sold = silent.flat_map(|(food, title)| {
            let sold = facts.get(title).into_iter().flatten();
            sold.map(|fact| Fact {
                phrase: food.clone(),
                ..fact.clone()
            })
        });
        let sold = sold.collect_vec();
        facts.into_values().flatten().chain(sold)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rstest::{fixture, rstest};

    use super::*;
    use crate::settings::Settings;

    #[fixture]
    #[once]
    fn foods() -> Foods {
        let settings = Settings::load(Path::new("settings.toml")).unwrap();
        Foods::load(&settings.knowledge.foods).unwrap()
    }

    #[rstest]
    fn fresh_food_keeps_days_and_preserved_or_frozen_food_far_longer(foods: &Foods) {
        let days = |name| foods.days(name);
        assert_eq!(["chicken", "ground beef"].map(days), [Some(2); 2]);
        assert_eq!(["milk", "whole milk"].map(days), [Some(7); 2]);
        assert_eq!(days("salmon fillet"), days("salmon"));
        assert!(days("egg") > days("spinach") && days("rice") > days("egg"));
        assert!(days("dried parsley") > days("parsley"));
        assert!(days("frozen spinach") > days("spinach") && days("ice cream") > Some(30));
        assert_eq!(["ice", "moon dust"].map(days), [None; 2]);
    }

    #[rstest]
    #[case::longer_name("whole milk", "milk")]
    #[case::shorter_name("milk", "whole milk")]
    #[case::kind_of_cheese("cheddar cheese", "cheese")]
    #[case::kind_of_cream("heavy cream", "cream")]
    #[case::kind_of_pasta("pasta", "spaghetti")]
    #[case::part("spinach", "spinach leaf")]
    #[case::part_of_a_kind("spinach", "baby spinach leaf")]
    #[case::unit("garlic", "garlic clove")]
    #[case::part_of_fresh_food("basil", "fresh basil leaf")]
    #[case::title_of_the_row("ground pepper", "pepper")]
    #[case::kind_of_pepper("ground pepper", "black pepper")]
    fn a_name_of_a_food_serves_as_another_name_of_it(
        foods: &Foods,
        #[case] home: &str,
        #[case] wanted: &str,
    ) {
        assert!(foods.names(wanted).contains(home));
    }

    #[rstest]
    #[case("cream", "sour cream")]
    #[case("cream", "ice cream")]
    #[case("sour cream", "cream")]
    #[case("green onion", "onion")]
    #[case("cheese", "cream cheese")]
    #[case("almond", "almond flour")]
    #[case("anchovy", "anchovy paste")]
    #[case("celery", "celery root")]
    #[case("rice", "rice vinegar")]
    #[case("bell pepper", "pepper")]
    #[case("cheddar cheese", "swiss cheese")]
    fn another_food_or_a_product_made_of_a_food_does_not_serve_as_it(
        foods: &Foods,
        #[case] home: &str,
        #[case] wanted: &str,
    ) {
        assert!(!foods.names(wanted).contains(home));
    }

    #[rstest]
    #[case("salt and pepper", &["salt", "pepper"])]
    #[case("half and half", &["half and half"])]
    #[case("pork and bean", &["pork and bean"])]
    fn an_entry_that_joins_two_foods_names_both_and_a_dish_of_two_foods_is_one(
        foods: &Foods,
        #[case] entry: &str,
        #[case] parts: &[&str],
    ) {
        assert_eq!(foods.parts(entry), parts);
    }
}
