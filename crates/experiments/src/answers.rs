//! Asks the whole app for dinner as many people would, and looks at what comes back besides the
//! dishes: which reasons are given and whether they hold, what a plan saves at the till, and how long
//! an answer takes.

use std::time::Instant;

use anyhow::Result;
use assistant::Assistant;
use assistant::domain::{Request, Verdict};
use food_counsellor::eval::benchmark::Person;
use food_counsellor::pack;
use itertools::{Itertools, iproduct};
use polars::prelude::{DataType, LazyFrame, QuantileMethod, col, cols, len, lit};
use rayon::prelude::*;
use serde::Serialize;

use crate::lab::{Lab, dinner, frame};

/// The beginning of the sentence that names the rating a dish depends on, and what follows it.
const DECISIVE: (&str, &str) = ("Suggested because you liked ", "; without that rating");

/// Why one dish was offered.
#[derive(Serialize)]
struct Reason<'a> {
    fridge: &'a str,
    /// Whether the person has enough likes for the learned taste.
    learned: bool,
    reason: String,
    /// Whether the dish leaves the list without the rating the reason names, if it names one.
    holds: Option<bool>,
}

/// How many foods one person buys for the dishes of the list, and for those of the plan.
#[derive(Serialize)]
struct Shopping<'a> {
    fridge: &'a str,
    list: usize,
    plan: usize,
}

#[derive(Serialize)]
struct Time {
    milliseconds: f64,
}

pub fn run(lab: &Lab) -> Result<()> {
    let config = &lab.config.answers;
    let app = pack::open(&lab.settings.packed)?;
    let judge = lab.judge(&lab.split.known, config.people)?;
    let weights = app.defaults().weights;
    let request = |person: &Person, fridge: &str| Request {
        pantry: config.fridges[fridge].clone(),
        ..dinner(&app.defaults(), weights, person.verdicts.clone())
    };
    let cases = iproduct!(config.fridges.keys(), judge.people()).collect_vec();
    let asked = cases.par_iter().map(|&(fridge, person)| {
        let request = request(person, fridge);
        let answer = app.answer(&request)?;
        let missing = answer.dishes.iter().flat_map(|dish| &dish.missing);
        let shopping = Shopping {
            fridge,
            list: missing.unique().count(),
            plan: app.plan(&request)?.shopping.len(),
        };
        let reasons = answer.dishes.iter().map(|dish| {
            Ok(Reason {
                fridge,
                learned: person.liked.len() >= lab.settings.pipeline.switch_at,
                reason: dish.reason.clone(),
                holds: holds(&app, &request, dish.recipe, &dish.reason)?,
            })
        });
        Ok((reasons.collect::<Result<Vec<_>>>()?, shopping))
    });
    let (reasons, shopping): (Vec<_>, Vec<_>) = asked.collect::<Result<_>>()?;
    let reasons = reasons.into_iter().flatten().collect_vec();
    lab.save("reasons", summary(lab, frame(&reasons)?))?;
    lab.save("shopping", saved(lab, frame(&shopping)?))?;

    // One request after the other, as one server core would answer them.
    let spread = (cases.len() / config.timed).max(1);
    let times = cases.iter().step_by(spread).map(|(fridge, person)| {
        let request = request(person, fridge);
        let start = Instant::now();
        app.answer(&request)?;
        let milliseconds = start.elapsed().as_secs_f64() * 1000.0;
        Ok(Time { milliseconds })
    });
    let times = frame(&times.collect::<Result<Vec<_>>>()?)?;
    let level = |&level: &f64| {
        let time = col("milliseconds").quantile(lit(level), QuantileMethod::Linear);
        time.alias(format!("{level}"))
    };
    let levels = config.levels.iter().map(level).collect_vec();
    lab.save("times", times.select(levels))
}

/// Whether `dish` leaves the list once the rating that `reason` names is taken out of `request` and
/// the app answers again from the start. Several dishes can share a name; one that decides is enough.
fn holds(app: &Assistant, request: &Request, dish: u32, reason: &str) -> Result<Option<bool>> {
    let (before, after) = DECISIVE;
    let named = reason.split_once(before);
    let Some((name, _)) = named.and_then(|(_, rest)| rest.split_once(after)) else {
        return Ok(None);
    };
    let recipes = &app.pipeline.catalogue.recipes;
    let liked = request.verdicts.iter().filter_map(Verdict::liked);
    let liked = liked.filter(|&liked| recipes[liked as usize].name == name);
    let gone = liked.unique().map(|liked| {
        let mut without = request.clone();
        without.verdicts.retain(|verdict| verdict.recipe != liked);
        let answer = app.answer(&without)?;
        Ok(answer.dishes.iter().all(|other| other.recipe != dish))
    });
    gone.process_results(|mut gone| Some(gone.contains(&true)))
}

/// The share of dishes whose reason holds each kind of sentence, and the share of the ratings named
/// as decisive that are.
fn summary(lab: &Lab, reasons: LazyFrame) -> LazyFrame {
    let share = |(kind, words): (&String, &String)| {
        let has = col("reason").str().contains(lit(words.as_str()), true);
        has.cast(DataType::Float64).mean().alias(kind.as_str())
    };
    let mut shares = lab.config.answers.sentences.iter().map(share).collect_vec();
    shares.extend([
        len().alias("dishes"),
        col("holds").count().alias("named"),
        col("holds").sum().alias("hold"),
    ]);
    let part = ["fridge", "learned"].map(col);
    reasons
        .group_by(part.clone())
        .agg(shares)
        .sort_by_exprs(part, Default::default())
}

/// The foods to buy for the plan against those for the dishes of the list.
fn saved(lab: &Lab, shopping: LazyFrame) -> LazyFrame {
    shopping
        .with_column((col("list") - col("plan")).alias("saved"))
        .group_by([col("fridge")])
        .agg([
            len().alias("requests"),
            cols(["list", "plan", "saved"]).as_expr().mean(),
            lab.margin("saved").alias("margin"),
        ])
        .sort(["fridge"], Default::default())
}
