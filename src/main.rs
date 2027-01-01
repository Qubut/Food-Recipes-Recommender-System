//! Command line entry point.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use food_counsellor::data::mentions::mentions;
use food_counsellor::data::{self, Tables};
use food_counsellor::eval::benchmark::compare;
use food_counsellor::eval::evaluation::Split;
use food_counsellor::settings::{Model, Settings};
use food_counsellor::{hub, pack};
use polars::prelude::{CsvWriter, DataFrame, SerWriter};

#[derive(Parser)]
#[command(about = "Food counselling assistant")]
struct Cli {
    /// Settings file.
    #[arg(long, default_value = "settings.toml", global = true)]
    settings: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch the dataset and the trained models, unless they are already here.
    Download,
    /// Publish the dataset and the trained models. Takes an access token of their owner.
    Upload,
    /// Find out which crawled recipe is which course recipe, by comparing their texts.
    Match,
    /// Label the recipes of food.com with what each is served as, from the tags people gave them.
    Courses,
    /// Find out which allergens the foods hold that a recipe may mention without listing them.
    Mentions,
    /// Build the recipe and rating tables from the raw sources.
    Prepare,
    /// Train on the training period and stop when the validation period stops improving.
    Tune,
    /// Train on everything known before the test period and keep the model.
    Train,
    /// Compare a trained model with the simpler methods. Settings are chosen on the
    /// validation period; the test period is for the final comparison only.
    Evaluate {
        #[arg(long, value_enum, default_value_t = Period::Validation)]
        on: Period,
    },
    /// Write the prepared tables, the rules and the trained model as the one file the Worker
    /// carries. Run it again after any of them changes.
    Pack,
}

/// A period that a method is judged on.
#[derive(Clone, Copy, ValueEnum)]
enum Period {
    Validation,
    Test,
}

impl Period {
    /// The ratings before the period, those in it, and the model trained on the ones before.
    fn of<'a>(
        self,
        split: &'a Split,
        model: &'a Model,
    ) -> (&'a DataFrame, &'a DataFrame, &'a Path) {
        match self {
            Self::Validation => (&split.train, &split.validation, &model.tuned),
            Self::Test => (&split.known, &split.test, &model.weights),
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let settings = Settings::load(&cli.settings)?;
    let taste = &settings.methods.taste;
    let split = || -> Result<(Tables, Split)> {
        let tables = Tables::load(&settings).context("run prepare first")?;
        let split = Split::by_time(&tables.ratings, &settings.evaluation)?;
        Ok((tables, split))
    };
    let train = |before: Period, patience: usize, run: &str| -> Result<()> {
        let (tables, split) = split()?;
        let (past, _, weights) = before.of(&split, &settings.model);
        let model = taste.train(
            past,
            &split.validation,
            tables.recipes.height(),
            &settings.methods.popular,
            &settings.model.runs.join(run),
            patience,
        )?;
        Ok(model.save(weights)?)
    };
    let write = |mut table: DataFrame, path: &Path| -> Result<usize> {
        CsvWriter::new(fs_err::File::create(path)?).finish(&mut table)?;
        Ok(table.height())
    };
    match cli.command {
        Command::Download => hub::download(&settings)?,
        Command::Upload => hub::upload(&settings)?,
        Command::Match => {
            let matches = write(data::matches(&settings)?, &settings.matching.table)?;
            println!("{matches} recipes found");
        }
        Command::Mentions => {
            let config = &settings.knowledge.mentions;
            let mentions = write(mentions(config)?, &config.table)?;
            println!("{mentions} allergens of foods found");
        }
        Command::Courses => {
            let courses = data::courses::write(&settings.kinds)?;
            println!("{courses} recipes labelled");
        }
        Command::Prepare => {
            let mut tables = Tables::build(&settings)?;
            tables.save(&settings)?;
            println!("{}\n{}", tables.recipes, tables.ratings);
        }
        Command::Tune => train(Period::Validation, taste.patience, "tune")?,
        Command::Train => train(Period::Test, taste.epochs, "train")?,
        Command::Evaluate { on } => {
            let (tables, split) = split()?;
            let (past, future, weights) = on.of(&split, &settings.model);
            let model = taste.load(tables.recipes.height(), weights);
            let scores = compare(
                &tables.recipes,
                past,
                future,
                &model.context("run download or train first")?,
                &settings.methods,
                &settings.evaluation,
                &settings.benchmark,
            )?;
            println!("{scores}");
        }
        Command::Pack => pack::save(&pack::load(&settings)?, &settings.packed)?,
    }
    Ok(())
}
