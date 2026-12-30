//! Reads the texts of the prepared dishes: which food classes each dish holds, by which name its
//! ingredients are known, and what one swapped ingredient would change. What an ingredient holds
//! comes from the knowledge tables; the swaps and the quantile come from the rules file.
//!
//! The result is the catalogue the assistant answers from, so no text is read while answering.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use assistant::api::Serving;
use assistant::catalogue::{Aliases, Catalogue, Ingredient, Kind, Recipe, Swap};
use filtering::{Choice, Dish, choice_verdict};
use ingredients::{Fact, Knowledge, Words, folded};
use itertools::{Itertools, izip};
use polars::prelude::{
    ChunkQuantile, DataFrame, Float64Chunked, JsonFormat, JsonWriter, LazyFrame, NewChunkedArray,
    PolarsError, PolarsResult, QuantileMethod, SerWriter,
};
use scoring::{FULL, Wish, points};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use snafu::{ResultExt, Snafu};

use crate::data;
use crate::foods::{Foods, FoodsConfig};

/// Why the rules cannot be used. A diet judged from half a table would be wrong without anyone
/// noticing, so every fault stops the load.
#[derive(Debug, Snafu)]
pub enum RulesError {
    #[snafu(display("cannot read rules {}", path.display()))]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("rules {} are invalid", path.display()))]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[snafu(display("cannot read the food table {}", path.display()))]
    Table { path: PathBuf, source: PolarsError },
    #[snafu(transparent)]
    Phrases { source: ingredients::BuildError },
}

/// Where the knowledge about food is read from.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeConfig {
    /// The rules file.
    pub rules: PathBuf,
    /// Name and canonical name of ingredients; a missing file changes nothing.
    pub aliases: PathBuf,
    /// Share of all dishes an ingredient must appear in to count as a staple. Staples are
    /// treated as at home, unless a requested limit forbids their class.
    pub staple_share: f32,
    pub foods: FoodsConfig,
}

/// Everything the rules file declares, validated as one document.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesFile {
    /// Folder of the knowledge tables.
    knowledge: PathBuf,
    quantile: f64,
    not_food: BTreeSet<String>,
    unchecked: BTreeMap<Choice, Vec<String>>,
    swaps: BTreeMap<String, String>,
}

/// One dish of the prepared table with its texts. Nutrition is per 100 g.
#[derive(Debug, Clone, Deserialize)]
pub struct Row {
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
    pub ingredients: BTreeSet<String>,
    pub directions: Option<String>,
}

/// What the texts of one dish say.
struct Reading {
    /// Its ingredients by their canonical names, as the pantry names them.
    ingredients: BTreeSet<String>,
    held: Dish,
    /// What it would hold after each swap; `None` when it does not use the ingredient.
    swapped: Vec<Option<Dish>>,
}

/// The rules as loaded once.
#[derive(Debug, Clone)]
pub struct Rules {
    knowledge: Knowledge,
    pub foods: Foods,
    /// Quantile at which minutes and steps count as the highest, so one extreme dish cannot
    /// compress the scale of every other dish.
    pub quantile: f64,
    /// Entries of the ingredient lists that nobody eats, such as a toothpick.
    not_food: BTreeSet<String>,
    /// What an ingredient list cannot show, by limit name.
    pub unchecked: BTreeMap<Choice, Vec<String>>,
    /// Each ingredient that may be replaced, and by what, in name order.
    pub swaps: BTreeMap<String, String>,
    pub aliases: Aliases,
}

impl Rules {
    /// Loads the rules file and the tables it points to. A misspelt key, or a limit nobody can
    /// choose, stops the load. Without a file of aliases every ingredient stands for itself.
    pub fn load(config: &KnowledgeConfig) -> Result<Self, RulesError> {
        #[derive(Deserialize)]
        struct Known {
            phrase: String,
        }
        #[derive(Deserialize)]
        struct Alias {
            name: String,
            canonical: Option<String>,
        }
        fn table<T: DeserializeOwned>(
            path: &Path,
            read: fn(&Path) -> PolarsResult<LazyFrame>,
        ) -> Result<Vec<T>, RulesError> {
            read(path)
                .and_then(LazyFrame::collect)
                .and_then(|table| rows(&table))
                .context(TableSnafu { path })
        }

        let path = &config.rules;
        let text = std::fs::read_to_string(path).context(ReadSnafu { path })?;
        let file: RulesFile = toml::from_str(&text).context(ParseSnafu { path })?;
        let phrases: Vec<Known> = table(&file.knowledge.join("phrases.parquet"), data::parquet)?;
        let facts = file.knowledge.join("phrase_classes.parquet");
        let facts: Vec<Fact> = table(&facts, data::parquet)?;
        let aliases = Some(config.aliases.as_path()).filter(|path| path.exists());
        let aliases: Option<Vec<Alias>> = aliases.map(|path| table(path, data::csv)).transpose()?;
        let path = &config.foods.table;
        let foods = Foods::load(&config.foods).context(TableSnafu { path })?;
        let phrases = phrases.into_iter().map(|known| known.phrase);
        // The first row of a name counts.
        let aliases = aliases.into_iter().flatten().rev();
        let aliases =
            aliases.filter_map(|alias| Some((alias.name.to_lowercase(), alias.canonical?)));
        Ok(Self {
            knowledge: Knowledge::new(phrases, foods.corrected(facts))?,
            foods,
            quantile: file.quantile,
            not_food: file.not_food,
            unchecked: file.unchecked,
            swaps: file.swaps,
            aliases: Aliases(aliases.collect()),
        })
    }

    /// The prepared dishes with everything their texts say worked out. Row `n` must be recipe `n`.
    pub fn catalogue(&self, rows: Vec<Row>) -> PolarsResult<Catalogue> {
        let readings = rows.iter().map(|row| self.read(row)).collect_vec();
        let uses = izip!(0_u32.., &readings)
            .flat_map(|(recipe, dish)| dish.ingredients.iter().map(move |name| (name, recipe)));
        let mut uses = uses.into_group_map();
        let substitutes = self.swaps.values().map(|to| self.aliases.canonical(to));
        let ingredients = numbered(uses.keys().map(|name| (*name).clone()).chain(substitutes));
        let held = numbered(readings.iter().flat_map(|dish| {
            let swapped = dish.swapped.iter().flatten();
            swapped.chain([&dish.held]).cloned()
        }));
        let swap = |(place, (from, to)): (usize, (&String, &String))| {
            let (word, by) = (folded(from), folded(to));
            let names = |name: &String| Words::new([name], "").swapped(&word, &by).is_some();
            let replaced = ingredients.iter().filter(|(name, _)| names(name));
            let changed = |(recipe, dish): (u32, &Reading)| {
                let changed = dish.swapped[place].as_ref()?;
                Some((recipe, held[changed]))
            };
            Swap {
                from: from.clone(),
                to: to.clone(),
                replaced: replaced.map(|(_, &number)| number).collect(),
                substitute: ingredients[&self.aliases.canonical(to)],
                dishes: izip!(0.., &readings).filter_map(changed).collect(),
            }
        };
        let swaps = self.swaps.iter().enumerate().map(swap).collect();
        let line = |row: &Row| row.name.to_lowercase().replace(['\r', '\n'], " ");
        let names = rows.iter().map(line).join("\n");
        let effort = self.effort(&rows)?;
        let recipes = izip!(rows, &readings, effort)
            .map(|(row, dish, effort)| Recipe {
                recipe: row.recipe,
                name: row.name,
                kind: row.kind,
                slug: row.slug,
                kcal: row.kcal,
                protein: row.protein,
                carbohydrates: row.carbohydrates,
                fat: row.fat,
                minutes: row.minutes,
                steps: row.steps,
                effort,
                serving: row.serving,
                serving_source: row.serving_source,
                ingredients: dish
                    .ingredients
                    .iter()
                    .map(|name| ingredients[name])
                    .collect(),
                held: held[&dish.held],
            })
            .collect_vec();
        let ingredients = ingredients
            .keys()
            .map(|name| Ingredient {
                name: name.clone(),
                kinds: self.foods.names(name),
                dishes: uses.remove(name).unwrap_or_default(),
            })
            .collect_vec();
        let foods = ingredients.iter().flat_map(|ingredient| &ingredient.kinds);
        let keeps = foods.filter_map(|food| Some((food.clone(), self.foods.days(food)?)));
        Ok(Catalogue {
            keeps: keeps.collect(),
            ingredients,
            verdicts: Choice::ALL
                .into_iter()
                .map(|choice| {
                    let verdicts = held.keys().map(|held| choice_verdict(choice, held));
                    (choice, verdicts.collect())
                })
                .collect(),
            held: held.into_keys().collect(),
            recipes,
            swaps,
            names,
        })
    }

    /// How little work each dish is among all of them. One of unknown duration counts as taking the
    /// typical time.
    fn effort(&self, rows: &[Row]) -> PolarsResult<Vec<u32>> {
        let minutes = |row: &Row| row.minutes.map(|minutes| minutes.ceil() as u32);
        let time = span(rows.iter().filter_map(minutes), self.quantile)?;
        let steps = span(rows.iter().map(|row| row.steps), self.quantile)?;
        let half = |amount, span: Span| points(Wish::low(FULL / 2, amount, span.low, span.high));
        let effort =
            |row| half(minutes(row).unwrap_or(time.typical), time) + half(row.steps, steps);
        Ok(rows.iter().map(effort).collect())
    }

    fn read(&self, row: &Row) -> Reading {
        let directions = row.directions.as_deref().unwrap_or_default();
        let ingredients = row.ingredients.iter().map(|name| self.foods.read(name));
        let words = Words::new(ingredients, &format!("{}\n{directions}", row.name));
        let swapped = |(from, to): (&String, &String)| {
            let words = words.swapped(&folded(from), &folded(to))?;
            Some(self.knowledge.held(&words))
        };
        let food = row.ingredients.difference(&self.not_food);
        Reading {
            ingredients: self.aliases.canonical_all(food),
            held: self.knowledge.held(&words),
            swapped: self.swaps.iter().map(swapped).collect(),
        }
    }

    /// What one ingredient holds on its own.
    pub fn ingredient(&self, name: &str) -> Dish {
        self.knowledge
            .held(&Words::new([self.foods.read(&name.to_owned())], ""))
    }
}

/// Each distinct value with its place in their order.
fn numbered<T: Ord>(values: impl Iterator<Item = T>) -> BTreeMap<T, u32> {
    let distinct: BTreeSet<T> = values.collect();
    izip!(distinct, 0..).collect()
}

/// The range of a measure over all dishes, against which a low amount is judged.
#[derive(Clone, Copy)]
struct Span {
    low: u32,
    typical: u32,
    high: u32,
}

/// The span of `values` with its high end at the quantile `clip`. Without values every dish
/// counts alike.
fn span(values: impl Iterator<Item = u32>, clip: f64) -> PolarsResult<Span> {
    let values = Float64Chunked::from_iter_values("".into(), values.map(f64::from));
    let at = |quantile| -> PolarsResult<u32> {
        let value = values.quantile(quantile, QuantileMethod::Linear)?;
        Ok(value.unwrap_or_default().ceil() as u32)
    };
    Ok(Span {
        low: at(0.0)?,
        typical: at(0.5)?,
        high: at(clip)?,
    })
}

/// Every row of `frame` as a `T`. A column that is missing, or a value of the wrong kind, is an
/// error that names it.
pub fn rows<T: DeserializeOwned>(frame: &DataFrame) -> PolarsResult<Vec<T>> {
    let mut lines = Vec::new();
    JsonWriter::new(&mut lines)
        .with_json_format(JsonFormat::JsonLines)
        .finish(&mut frame.clone())?;
    let rows = serde_json::Deserializer::from_slice(&lines)
        .into_iter()
        .collect::<Result<_, _>>()
        .map_err(std::io::Error::from)?;
    Ok(rows)
}
