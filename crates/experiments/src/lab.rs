//! What every experiment starts from: the app's settings, tables and time split, and the values of
//! the experiments themselves.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::Result;
use assistant::api::Defaults;
use assistant::domain::{Left, MealTime, Request, Verdict, Weights};
use filtering::Choice;
use food_counsellor::data::Tables;
use food_counsellor::eval::benchmark::{BenchmarkConfig, Judge};
use food_counsellor::eval::evaluation::Split;
use food_counsellor::settings::{self, Settings};
use fs_err::File;
use polars::prelude::{
    CsvWriter, DataFrame, DataType, Expr, IntoLazy, JsonReader, LazyFrame, SerReader, SerWriter,
    col, len, lit,
};
use serde::{Deserialize, Serialize};

/// The values of the experiments. A misspelt key stops the run.
#[derive(Deserialize)]
pub struct Config {
    pub output: PathBuf,
    pub interval: f64,
    pub example: Request,
    pub explore: Explore,
    pub methods: Methods,
    pub month: Month,
    pub answers: Answers,
    pub labels: BTreeMap<Choice, Labels>,
    pub attack: Attack,
}

#[derive(Deserialize)]
pub struct Answers {
    pub people: u32,
    /// Food at home with the days it has been there, by the name of the fridge.
    pub fridges: BTreeMap<String, BTreeMap<String, u32>>,
    /// Words that tell the kinds of sentence of a reason apart, by the name of the kind.
    pub sentences: BTreeMap<String, String>,
    pub timed: usize,
    pub levels: Vec<f64>,
}

/// Tags of food.com whose dishes keep a choice, and tags whose dishes break it.
#[derive(Deserialize)]
pub struct Labels {
    pub keep: Vec<String>,
    #[serde(rename = "break")]
    pub broken: Vec<String>,
}

#[derive(Deserialize)]
pub struct Attack {
    pub seed: u64,
    pub people: u32,
    pub targets: usize,
    pub kind: String,
    pub likes: u32,
    pub profiles: Vec<u32>,
    pub favourites: u32,
    pub fillers: u32,
    pub stars: u8,
    pub item_knn: Neighbours,
    pub ridge: f32,
}

#[derive(Deserialize)]
pub struct Neighbours {
    pub neighbours: usize,
    pub shrinkage: f32,
}

#[derive(Deserialize)]
pub struct Explore {
    pub levels: Vec<f64>,
    pub ingredients: u32,
    pub curve_step: u32,
    pub energy: Energy,
}

#[derive(Deserialize)]
pub struct Energy {
    /// By the name of the column that holds the grams.
    pub kcal_per_gram: BTreeMap<String, f64>,
    pub right: f64,
    pub wrong: f64,
}

#[derive(Deserialize)]
pub struct Methods {
    pub seeds: Vec<u64>,
    pub tuning_people: u32,
    pub item_knn: ItemKnn,
    pub ease: Ease,
}

#[derive(Deserialize)]
pub struct ItemKnn {
    pub neighbours: Vec<usize>,
    pub shrinkages: Vec<f32>,
}

#[derive(Deserialize)]
pub struct Ease {
    pub dishes: usize,
    pub ridges: Vec<f32>,
}

#[derive(Deserialize)]
pub struct Month {
    pub people: u32,
    pub evenings: u32,
    pub lasts: Vec<u32>,
    pub recent: u32,
    pub households: BTreeMap<String, Household>,
}

/// What a household cares about and what it tells the app.
#[derive(Deserialize)]
pub struct Household {
    #[serde(flatten)]
    pub weights: Weights,
    /// Whether the app learns how long each food has been at home.
    pub ages: bool,
}

pub struct Lab {
    pub settings: Settings,
    pub config: Config,
    pub tables: Tables,
    pub split: Split,
}

impl Lab {
    pub fn open(settings: &Path, config: &Path) -> Result<Self> {
        let settings = Settings::load(settings)?;
        let tables = Tables::load(&settings)?;
        Ok(Self {
            config: settings::read(config)?,
            split: Split::by_time(&tables.ratings, &settings.evaluation)?,
            settings,
            tables,
        })
    }

    /// A judge of `people` persons of each group of the test period, known by their ratings in
    /// `past`.
    pub fn judge(&self, past: &DataFrame, people: u32) -> Result<Judge> {
        let settings = &self.settings;
        let some = BenchmarkConfig {
            people,
            ..settings.benchmark.clone()
        };
        Ok(Judge::new(
            self.tables.recipes.height(),
            past,
            &self.split.test,
            &settings.methods,
            &settings.evaluation,
            &some,
        )?)
    }

    /// Prints a result and keeps it as a table of the output folder.
    pub fn save(&self, name: &str, table: LazyFrame) -> Result<()> {
        let mut table = table.collect()?;
        println!("{name}\n{table}");
        let file = self.create(&format!("{name}.csv"))?;
        Ok(CsvWriter::new(file).finish(&mut table)?)
    }

    /// An empty file in the output folder.
    pub fn create(&self, name: &str) -> Result<File> {
        fs_err::create_dir_all(&self.config.output)?;
        Ok(File::create(self.config.output.join(name))?)
    }

    /// Half the width of the interval of the mean of `value` over the rows of a group.
    pub fn margin(&self, value: &str) -> Expr {
        let rows = len().cast(DataType::Float64);
        lit(self.config.interval) * col(value).std(1) / rows.sqrt()
    }
}

/// The rows as a table with one column for each field.
pub fn frame<T: Serialize>(rows: &[T]) -> Result<LazyFrame> {
    let rows = Cursor::new(serde_json::to_vec(rows)?);
    let table = JsonReader::new(rows).infer_schema_len(None).finish()?;
    Ok(table.lazy())
}

/// What a person with the usual day asks for in the evening, before anything is eaten or at home.
pub fn dinner(day: &Defaults, weights: Weights, verdicts: Vec<Verdict>) -> Request {
    Request {
        limits: Default::default(),
        pantry: Default::default(),
        left: Some(Left {
            kcal: day.kcal_per_day,
            protein: Some(day.protein_per_day),
            carbohydrates: Some(day.carbohydrates_per_day),
            fat: Some(day.fat_per_day),
        }),
        max_minutes: None,
        portion: None,
        weights,
        verdicts,
        eaten: Vec::new(),
        critique: None,
        meal: Some(MealTime::Dinner),
        day_kcal: None,
    }
}
