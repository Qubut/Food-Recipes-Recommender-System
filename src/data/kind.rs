//! What each recipe is served as: a main dish, a dessert, a drink.
//!
//! The recipe file does not say it, so a drink could come up as dinner. The portal files part of
//! the recipes under a category that says it, and on food.com people tag a recipe as a main dish,
//! a dessert or a drink.
//! A recipe that neither of them settles takes the kind whose labelled recipes use the same words
//! in their names and the same ingredients (multinomial naive Bayes).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use assistant::catalogue::Kind;
use ingredients::folded;
use itertools::{Itertools, chain, izip};
use polars::prelude::{DataFrame, IntoLazy, NamedFrom, PolarsResult, Series, col};
use serde::Deserialize;
use snafu::{OptionExt, ResultExt};

use super::{DataError, NoneLabelledSnafu, RECIPES, TableSnafu, csv, parquet};
use crate::rules::rows;
use crate::settings::Settings;

/// Where the labelled recipes are, and what is served under each category.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindConfig {
    /// The portal's own categories: a table of `slug` and `category`.
    pub labels: PathBuf,
    /// Recipes of another site: a table of `name`, `ingredients` and `kind`.
    pub courses: PathBuf,
    /// The recipe file of food.com, from which `courses` is made.
    pub source: PathBuf,
    /// How many recipes of the other site one of the portal counts as.
    pub weight: f64,
    /// What a clue counts in a kind whose labelled recipes never have it.
    pub smoothing: f64,
    /// The kind of each category that has one. Any other category counts as no label.
    pub categories: BTreeMap<String, Kind>,
    /// The kind each course tag of food.com stands for.
    pub tags: BTreeMap<String, Kind>,
    /// Tags that say what a recipe is even when it is also tagged with the course it goes with.
    pub sure: BTreeMap<String, Kind>,
}

/// What a recipe says about its kind.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Clue {
    /// A word of the name.
    Word(String),
    /// A word of the name and the one after it. The last word is followed by nothing, and it often
    /// names the dish: a tomato dip is a dip.
    Pair(String, Option<String>),
    /// A whole ingredient name.
    Ingredient(String),
}

/// What a recipe with this name and these ingredients says about its kind.
fn clues(name: &str, ingredients: &[String]) -> Vec<Clue> {
    let name = folded(name);
    let words = name.split_whitespace().map(str::to_owned).collect_vec();
    let next = words.iter().skip(1).cloned().map(Some).chain([None]);
    let pairs = izip!(&words, next).map(|(word, next)| Clue::Pair(word.clone(), next));
    let ingredients = ingredients
        .iter()
        .map(|name| Clue::Ingredient(folded(name)));
    let single = words.iter().cloned().map(Clue::Word);
    chain!(single, pairs, ingredients).unique().collect()
}

/// A recipe whose kind is known, and how much it counts.
struct Example<'a> {
    clues: &'a [Clue],
    kind: Kind,
    weight: f64,
}

/// What the labelled recipes of one kind add up to.
#[derive(Debug, Default)]
struct Total {
    recipes: f64,
    clues: f64,
}

/// What the labelled recipes teach.
struct Learned<'a> {
    totals: BTreeMap<Kind, Total>,
    /// How many recipes of each kind have the clue.
    having: HashMap<&'a Clue, BTreeMap<Kind, f64>>,
    smoothing: f64,
}

impl<'a> Learned<'a> {
    fn from(examples: impl IntoIterator<Item = Example<'a>>, smoothing: f64) -> Self {
        let mut totals: BTreeMap<Kind, Total> = BTreeMap::new();
        let mut having: HashMap<&Clue, BTreeMap<Kind, f64>> = HashMap::new();
        for example in examples {
            let (kind, weight) = (example.kind, example.weight);
            let total = totals.entry(kind).or_default();
            total.recipes += weight;
            total.clues += weight * example.clues.len() as f64;
            for clue in example.clues {
                *having.entry(clue).or_default().entry(kind).or_default() += weight;
            }
        }
        Self {
            totals,
            having,
            smoothing,
        }
    }

    /// The kind that makes the clues likeliest. A clue no labelled recipe has says nothing. `None`
    /// when there was no recipe to learn from.
    fn likeliest(&self, clues: &[Clue]) -> Option<Kind> {
        let spread = self.smoothing * self.having.len() as f64;
        let known = clues.iter().filter_map(|clue| self.having.get(clue));
        let known = known.collect_vec();
        let likelihood = |(kind, total): (&Kind, &Total)| {
            let whole = (total.clues + spread).ln();
            let having = known.iter().map(|kinds| kinds.get(kind).unwrap_or(&0.0));
            let having = having.map(|having| (having + self.smoothing).ln() - whole);
            (total.recipes.ln() + having.sum::<f64>(), *kind)
        };
        let kinds = self.totals.iter().map(likelihood);
        let best = kinds.max_by(|a, b| a.0.total_cmp(&b.0));
        best.map(|(_, kind)| kind)
    }
}

/// Adds `kind` to the recipe table: the portal's own where it is known, or else the likeliest.
pub fn attach(settings: &Settings, recipes: DataFrame) -> Result<DataFrame, DataError> {
    let config = &settings.kinds;
    let table = TableSnafu { table: RECIPES };
    let portal = portal(config, &recipes).context(table)?;
    let courses = courses(config).context(TableSnafu { table: "courses" })?;
    let kinds = kinds(config, &portal, &courses).context(NoneLabelledSnafu)?;
    let kinds = kinds.iter().map(ToString::to_string).collect_vec();
    let kinds = Series::new("kind".into(), kinds);
    recipes.hstack(&[kinds.into()]).context(table)
}

/// The clues of each recipe, in table order, and its kind where the portal gives one.
fn portal(
    config: &KindConfig,
    recipes: &DataFrame,
) -> PolarsResult<Vec<(Vec<Clue>, Option<Kind>)>> {
    #[derive(Deserialize)]
    struct Row {
        name: String,
        ingredients: Vec<String>,
        category: Option<String>,
    }
    let table = recipes
        .clone()
        .lazy()
        .select([col("recipe"), col("slug"), col("name"), col("ingredients")])
        .left_join(csv(&config.labels)?, col("slug"), col("slug"))
        .sort(["recipe"], Default::default())
        .collect()?;
    let read = |row: Row| {
        let kind = row.category.and_then(|name| config.categories.get(&name));
        (clues(&row.name, &row.ingredients), kind.copied())
    };
    Ok(rows(&table)?.into_iter().map(read).collect())
}

/// The clues and the kind of each recipe of the other site.
fn courses(config: &KindConfig) -> PolarsResult<Vec<(Vec<Clue>, Kind)>> {
    #[derive(Deserialize)]
    struct Row {
        name: String,
        ingredients: Vec<String>,
        kind: Kind,
    }
    let table = parquet(&config.courses)?.collect()?;
    let read = |row: Row| (clues(&row.name, &row.ingredients), row.kind);
    Ok(rows(&table)?.into_iter().map(read).collect())
}

/// The kind of each recipe of the portal: its label, or else the likeliest. `None` when no recipe
/// has a label to learn from.
fn kinds(
    config: &KindConfig,
    portal: &[(Vec<Clue>, Option<Kind>)],
    courses: &[(Vec<Clue>, Kind)],
) -> Option<Vec<Kind>> {
    let own = portal.iter().filter_map(|(clues, kind)| {
        Some(Example {
            clues,
            kind: (*kind)?,
            weight: config.weight,
        })
    });
    let other = courses.iter().map(|(clues, kind)| Example {
        clues,
        kind: *kind,
        weight: 1.0,
    });
    let learned = Learned::from(own.chain(other), config.smoothing);
    let kind =
        |(clues, kind): &(Vec<Clue>, Option<Kind>)| kind.or_else(|| learned.likeliest(clues));
    portal.iter().map(kind).collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::data::Tables;

    #[test]
    fn a_label_stands_and_an_unlabelled_recipe_takes_the_kind_that_uses_its_words() {
        let config = Settings::load(Path::new("settings.toml")).unwrap().kinds;
        let recipe = |(name, kind)| (clues(name, &[]), kind);
        let portal = [
            ("Beer Punch", Some(Kind::Drink)),
            ("Chicken Stew", Some(Kind::Main)),
            ("Beer Can Chicken Stew", None),
            ("Iced Punch", None),
            ("Chicken Dip", None),
        ];
        let portal = portal.map(recipe);
        let courses = [(clues("Hot Dip", &[]), Kind::Snack)];
        let found = kinds(&config, &portal, &courses).unwrap();
        let expected = [
            Kind::Drink,
            Kind::Main,
            Kind::Main,
            Kind::Drink,
            Kind::Snack,
        ];
        assert_eq!(found, expected);
        let unlabelled = portal.map(|(clues, _)| (clues, None));
        assert_eq!(kinds(&config, &unlabelled, &[]), None);
    }

    /// Hides the label of every fifth labelled recipe and compares what is found with it.
    #[test]
    #[ignore = "needs the prepared artifacts"]
    fn a_hidden_sweet_or_drink_is_almost_never_taken_for_a_meal() {
        let settings = Settings::load(Path::new("settings.toml")).unwrap();
        let recipes = Tables::load(&settings).unwrap().recipes;
        let labelled = portal(&settings.kinds, &recipes).unwrap();
        let courses = courses(&settings.kinds).unwrap();
        let known = labelled.iter().positions(|(_, kind)| kind.is_some());
        let hidden = known.step_by(5).collect_vec();
        let mut shown = labelled.clone();
        hidden.iter().for_each(|&place| shown[place].1 = None);
        let found = kinds(&settings.kinds, &shown, &courses).unwrap();
        let pairs = hidden
            .iter()
            .map(|&place| (labelled[place].1.unwrap(), found[place]));
        let pairs = pairs.collect_vec();
        let dinner = &settings.meals.dinner.kinds;
        let share = |of: &dyn Fn(Kind) -> bool, taken: &dyn Fn(Kind, Kind) -> bool| {
            let of = pairs.iter().filter(|(kind, _)| of(*kind)).collect_vec();
            let taken = of.iter().filter(|(kind, found)| taken(*kind, *found));
            taken.count() as f64 / of.len() as f64
        };
        let right = share(&|_| true, &|kind, found| kind == found);
        let sweet = |kind| matches!(kind, Kind::Dessert | Kind::Drink);
        let sweets = share(&sweet, &|_, found| dinner.contains(&found));
        let kept = share(&|kind| dinner.contains(&kind), &|_, found| {
            dinner.contains(&found)
        });
        println!("right {right:.3}, sweets as dinner {sweets:.4}, meals kept {kept:.3}");
        assert!(right > 0.8 && sweets < 0.01 && kept > 0.9);
    }
}
