//! Command line entry point.

use std::fs::File;
use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use food_counsellor::data::{self, Tables};
use food_counsellor::eval::benchmark::compare;
use food_counsellor::eval::evaluation::Split;
use food_counsellor::settings::Settings;
use food_counsellor::{hub, pack};
use polars::prelude::{CsvWriter, SerWriter};
use snafu::{ResultExt, Whatever};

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

#[derive(Clone, Copy, ValueEnum)]
enum Period {
    Validation,
    Test,
}

#[snafu::report]
fn main() -> Result<(), Whatever> {
    let cli = Cli::parse();
    let settings = Settings::load(&cli.settings).whatever_context("no usable settings")?;
    let split = || -> Result<(Tables, Split), Whatever> {
        let tables = Tables::load(&settings).whatever_context("run prepare first")?;
        let split = Split::by_time(&tables.ratings, &settings.evaluation)
            .whatever_context("the ratings cannot be split")?;
        Ok((tables, split))
    };
    let taste = &settings.methods.taste;
    match cli.command {
        Command::Download => hub::download(&settings).whatever_context("download failed")?,
        Command::Upload => hub::upload(&settings).whatever_context("upload failed")?,
        Command::Match => {
            let mut matches = data::matches(&settings).whatever_context("matching failed")?;
            let path = &settings.matching.table;
            let file = File::create(path).whatever_context("the matches cannot be written")?;
            CsvWriter::new(file)
                .finish(&mut matches)
                .whatever_context("the matches cannot be written")?;
            println!("{} recipes found", matches.height());
        }
        Command::Courses => {
            let courses = data::courses::write(&settings.kinds)
                .whatever_context("the recipes of food.com cannot be labelled")?;
            println!("{courses} recipes labelled");
        }
        Command::Prepare => {
            let mut tables = Tables::build(&settings).whatever_context("preparation failed")?;
            tables
                .save(&settings)
                .whatever_context("preparation failed")?;
            println!("{}\n{}", tables.recipes, tables.ratings);
        }
        Command::Tune => {
            let (tables, split) = split()?;
            taste
                .train(
                    &split.train,
                    &split.validation,
                    tables.recipes.height(),
                    &settings.methods.popular,
                    &settings.model.runs.join("tune"),
                    taste.patience,
                )
                .and_then(|model| model.save(&settings.model.tuned))
                .whatever_context("tuning failed")?;
        }
        Command::Train => {
            let (tables, split) = split()?;
            taste
                .train(
                    &split.known,
                    &split.validation,
                    tables.recipes.height(),
                    &settings.methods.popular,
                    &settings.model.runs.join("train"),
                    taste.epochs,
                )
                .and_then(|model| model.save(&settings.model.weights))
                .whatever_context("training failed")?;
        }
        Command::Evaluate { on } => {
            let (tables, split) = split()?;
            let (past, future, weights) = match on {
                Period::Validation => (&split.train, &split.validation, &settings.model.tuned),
                Period::Test => (&split.known, &split.test, &settings.model.weights),
            };
            let model = taste
                .load(tables.recipes.height(), weights)
                .whatever_context("run download or train first")?;
            let scores = compare(
                &tables.recipes,
                past,
                future,
                &model,
                &settings.methods,
                &settings.evaluation,
                &settings.benchmark,
            )
            .whatever_context("evaluation failed")?;
            println!("{scores}");
        }
        Command::Pack => {
            pack::load(&settings)
                .and_then(|assistant| pack::save(&assistant, &settings.packed))
                .whatever_context("the assistant cannot be packed")?;
        }
    }
    Ok(())
}
