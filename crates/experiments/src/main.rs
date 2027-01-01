//! Measures the recommender with the code of the app: the same time split, models, limits and
//! pipeline. Run it from the folder of the app, after `prepare` and `train`.

mod answers;
mod attack;
mod ease;
mod example;
mod explore;
mod lab;
mod labels;
mod methods;
mod month;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, ValueEnum};

use crate::lab::Lab;

#[derive(Parser)]
struct Cli {
    experiment: Experiment,
    #[arg(long, default_value = "settings.toml")]
    settings: PathBuf,
    #[arg(long, default_value = "crates/experiments/experiments.toml")]
    config: PathBuf,
}

#[derive(Clone, ValueEnum)]
enum Experiment {
    /// What the app answers on one evening.
    Example,
    /// What the data looks like.
    Explore,
    /// Which method finds what people like later.
    Methods,
    /// What a month of dinners costs, and what each wish changes about it.
    Month,
    /// Which reasons the app gives, what a plan saves, and how long an answer takes.
    Answers,
    /// Whether the app reads diets and allergens as the authors of the recipes do.
    Labels,
    /// Who gets to see a dish that invented people push.
    Attack,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let lab = Lab::open(&cli.settings, &cli.config)?;
    let run = match cli.experiment {
        Experiment::Example => example::run,
        Experiment::Explore => explore::run,
        Experiment::Methods => methods::run,
        Experiment::Month => month::run,
        Experiment::Answers => answers::run,
        Experiment::Labels => labels::run,
        Experiment::Attack => attack::run,
    };
    run(&lab)
}
