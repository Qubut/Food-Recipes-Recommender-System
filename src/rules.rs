//! Reads the texts of the prepared dishes: which food classes each dish holds, by which name its
//! ingredients are known, and what one swapped ingredient would change. What an ingredient holds
//! comes from the knowledge tables; the swaps and the quantile come from the rules file.
//!
//! The result is the catalogue the assistant answers from, so no text is read while answering.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use assistant::catalogue::{Aliases, Catalogue, Entry, Ingredient, Recipe, Swap};
use filtering::{Choice, Class, Combination, Dish, Generator, choice_verdict};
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
use crate::data::mentions::MentionConfig;
use crate::foods::{Foods, FoodsConfig};
use crate::settings::{self, SettingsError};

/// Why the rules cannot be used. A diet judged from half a table would be wrong without anyone
/// noticing, so every fault stops the load.
#[derive(Debug, Snafu)]
pub enum RulesError {
    #[snafu(transparent)]
    File { source: SettingsError },
    #[snafu(display("cannot read the table {}", path.display()))]
    Table { path: PathBuf, source: csv::Error },
    #[snafu(display("cannot read the classes {}", path.display()))]
    Classes { path: PathBuf, source: PolarsError },
    #[snafu(transparent)]
    Phrases { source: ingredients::BuildError },
}

/// Where the knowledge about food is read from.
#[derive(Debug, Clone, Deserialize)]
pub struct KnowledgeConfig {
    /// The rules file.
    pub rules: PathBuf,
    /// Name and canonical name of ingredients; a missing file changes nothing.
    pub aliases: PathBuf,
    /// Share of all dishes an ingredient must appear in to count as a staple. Staples are
    /// treated as at home, unless a requested limit forbids their class.
    pub staple_share: f32,
    pub foods: FoodsConfig,
    pub mentions: MentionConfig,
}

/// What the rules file declares.
#[derive(Debug, Clone, Deserialize)]
pub struct Declared {
    /// Folder of the knowledge tables.
    knowledge: PathBuf,
    /// Quantile at which minutes and steps count as the highest, so one extreme dish cannot
    /// compress the scale of every other dish.
    pub quantile: f64,
    /// Entries of the ingredient lists that nobody eats, such as a toothpick.
    not_food: BTreeSet<String>,
    /// What an ingredient list cannot show, by limit name.
    pub unchecked: BTreeMap<Choice, Vec<String>>,
    /// Each ingredient that may be replaced, and by what, in name order.
    pub swaps: BTreeMap<String, String>,
}

/// One dish of the prepared table with its texts.
#[derive(Debug, Clone, Deserialize)]
pub struct Row {
    #[serde(flatten)]
    pub entry: Entry,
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
    pub declared: Declared,
    knowledge: Knowledge,
    pub foods: Foods,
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
        fn classes<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, RulesError> {
            data::parquet(path)
                .and_then(LazyFrame::collect)
                .and_then(|table| rows(&table))
                .context(ClassesSnafu { path })
        }

        let declared: Declared = settings::read(&config.rules)?;
        let known: Vec<Known> = classes(&declared.knowledge.join("phrases.parquet"))?;
        let facts: Vec<Fact> = classes(&declared.knowledge.join("phrase_classes.parquet"))?;
        let mentions: Vec<Fact> = table(&config.mentions.table)?;
        let foods = Foods::load(&config.foods)?;
        let aliases = config.aliases.exists().then(|| table(&config.aliases));
        let aliases: Vec<Alias> = aliases.transpose()?.unwrap_or_default();
        // The first row of a name counts.
        let aliases = aliases.into_iter().rev();
        let aliases =
            aliases.filter_map(|alias| Some((alias.name.to_lowercase(), alias.canonical?)));
        let known: BTreeSet<String> = known.into_iter().map(|known| known.phrase).collect();
        let facts = foods.corrected(&known, facts).collect_vec();
        let claims = Choice::ALL.into_iter().flat_map(claims);
        Ok(Self {
            knowledge: Knowledge::new(known, facts, claims)?.extended(mentions)?,
            declared,
            foods,
            aliases: Aliases(aliases.collect()),
        })
    }

    /// The prepared dishes with everything their texts say worked out. Row `n` must be recipe `n`.
    pub fn catalogue(&self, rows: Vec<Row>) -> PolarsResult<Catalogue> {
        let readings = rows.iter().map(|row| self.read(row)).collect_vec();
        let uses = izip!(0_u32.., &readings)
            .flat_map(|(recipe, dish)| dish.ingredients.iter().map(move |name| (name, recipe)));
        let mut uses = uses.into_group_map();
        let substitutes = self
            .declared
            .swaps
            .values()
            .map(|to| self.aliases.canonical(to));
        let ingredients = numbered(uses.keys().map(|name| (*name).clone()).chain(substitutes));
        let held = numbered(readings.iter().flat_map(|dish| {
            let swapped = dish.swapped.iter().flatten();
            swapped.chain([&dish.held]).cloned()
        }));
        let swap = |(place, (from, to)): (usize, (&String, &String))| {
            let (word, by) = (folded(from), folded(to));
            let names = |name: &String| Words::new([name], "", "").swapped(&word, &by).is_some();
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
        let swaps = self.declared.swaps.iter().enumerate().map(swap).collect();
        let line = |row: &Row| row.entry.name.to_lowercase().replace(['\r', '\n'], " ");
        let names = rows.iter().map(line).join("\n");
        let effort = self.effort(&rows)?;
        let recipes = izip!(rows, &readings, effort)
            .map(|(row, dish, effort)| {
                let names = dish.ingredients.iter();
                Recipe {
                    entry: row.entry,
                    effort,
                    ingredients: names.map(|name| ingredients[name]).collect(),
                    held: held[&dish.held],
                }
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
        let clip = self.declared.quantile;
        let entries = rows.iter().map(|row| &row.entry);
        let time = span(entries.clone().filter_map(Entry::whole_minutes), clip)?;
        let steps = span(entries.clone().map(|entry| entry.steps), clip)?;
        let half = |amount, span: Span| points(Wish::low(FULL / 2, amount, span.low, span.high));
        let effort = |entry: &Entry| {
            let minutes = entry.whole_minutes().unwrap_or(time.typical);
            half(minutes, time) + half(entry.steps, steps)
        };
        Ok(entries.map(effort).collect())
    }

    fn read(&self, row: &Row) -> Reading {
        let directions = row.directions.as_deref().unwrap_or_default();
        let words = self.words(row.ingredients.iter(), &row.entry.name, directions);
        let swapped = |(from, to): (&String, &String)| {
            let words = words.swapped(&folded(from), &folded(to))?;
            Some(self.knowledge.held(&words))
        };
        let food = row.ingredients.difference(&self.declared.not_food);
        let food = self.aliases.canonical_all(food);
        let food = food.iter().flat_map(|entry| self.foods.parts(entry));
        Reading {
            ingredients: food.map(str::to_owned).collect(),
            held: self.knowledge.held(&words),
            swapped: self.declared.swaps.iter().map(swapped).collect(),
        }
    }

    /// The texts of a dish with each ingredient under the name the tables know it by.
    fn words<'a>(
        &'a self,
        ingredients: impl Iterator<Item = &'a String>,
        name: &str,
        directions: &str,
    ) -> Words {
        let ingredients = ingredients.map(|name| self.foods.read(name));
        Words::new(ingredients, name, directions)
    }

    /// What a dish outside the catalogue holds.
    pub fn dish<'a>(
        &'a self,
        ingredients: impl Iterator<Item = &'a String>,
        name: &str,
        directions: &str,
    ) -> Dish {
        self.knowledge
            .held(&self.words(ingredients, name, directions))
    }

    /// What one ingredient holds on its own.
    pub fn ingredient(&self, name: &str) -> Dish {
        self.dish([name.to_owned()].iter(), "", "")
    }
}

/// The words by which the name of a dish says that it keeps `choice`, with the classes it is then
/// free of: a "vegan" dish holds no egg, and a "gluten free" one no gluten.
fn claims(choice: Choice) -> impl Iterator<Item = (String, Vec<Class>)> {
    let generators = choice.shown().into_iter();
    let free = generators.filter_map(|generator| match generator {
        Generator::No(Combination::Alone(class)) | Generator::Allergy(class) => Some(class),
        Generator::No(Combination::With(..)) | Generator::Sourced(_) => None,
    });
    let free = free.collect_vec();
    let words = match choice {
        Choice::Diet(diet) => vec![diet.to_string()],
        // The last word of "tree_nut" is the one a name uses.
        Choice::Allergy(class) => class.to_string().rsplit('_').next().map_or(vec![], |food| {
            vec![
                format!("no {food}"),
                format!("{food} free"),
                format!("{food}less"),
            ]
        }),
    };
    words.into_iter().map(move |words| (words, free.clone()))
}

/// Every row of the CSV file at `path`, whose first row names the columns.
pub fn table<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, RulesError> {
    csv::Reader::from_path(path)
        .and_then(|file| file.into_deserialize().collect())
        .context(TableSnafu { path })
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
