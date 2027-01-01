//! Holds what the app reads from an ingredient list against what people say of their own recipes.
//!
//! The recipes come from food.com, where whoever writes one tags it with the diets it keeps and the
//! foods it is made of. The app never reads those tags, so they are a second opinion on every limit.

use anyhow::Result;
use filtering::{Choice, Dish, Verdict, choice_verdict};
use food_counsellor::data::courses;
use food_counsellor::pack;
use food_counsellor::rules::{Rules, rows};
use itertools::{Itertools, chain, iproduct};
use polars::prelude::{DataType, LazyFrame, col, len, lit};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::lab::{Lab, frame};

#[derive(Deserialize)]
struct Recipe {
    name: String,
    steps: Option<String>,
    ingredients: Vec<String>,
    tags: Vec<String>,
}

/// A recipe with one of its tags and what the app makes of the choice the tag speaks about.
#[derive(Serialize)]
struct Judged<'a> {
    choice: Choice,
    tag: &'a str,
    /// Whether the tag says that the recipe keeps the choice or breaks it.
    says: &'static str,
    verdict: Verdict,
    recipe: &'a str,
    ingredients: String,
}

/// What one choice makes of one dish.
#[derive(Serialize)]
struct Kept {
    choice: Choice,
    verdict: Verdict,
}

pub fn run(lab: &Lab) -> Result<()> {
    let recipes = courses::recipes(&lab.settings.kinds.source)?.collect()?;
    let recipes: Vec<Recipe> = rows(&recipes)?;
    let rules = Rules::load(&lab.settings.knowledge)?;
    // An unknown ingredient counts as holding everything, so its dish says nothing about the reading.
    let known = recipes.par_iter().filter(|recipe| {
        let mut ingredients = recipe.ingredients.iter();
        ingredients.all(|name| rules.ingredient(name) != Dish::unknown())
    });
    let known: Vec<&Recipe> = known.collect();
    let (whole, all) = (known.len(), recipes.len());
    println!("{whole} of {all} recipes use known ingredients only");
    let judged = known.into_par_iter().flat_map_iter(|recipe| {
        let steps = recipe.steps.as_deref().unwrap_or_default();
        let held = rules.dish(recipe.ingredients.iter(), &recipe.name, steps);
        let labels = lab.config.labels.iter();
        let labels = labels.flat_map(|(choice, labels)| {
            let keep = labels.keep.iter().map(|tag| (tag, "keep"));
            let broken = labels.broken.iter().map(|tag| (tag, "break"));
            chain!(keep, broken).map(move |(tag, says)| (*choice, tag, says))
        });
        let said = labels.filter(|(_, tag, _)| recipe.tags.contains(tag));
        said.map(move |(choice, tag, says)| Judged {
            choice,
            tag,
            says,
            verdict: choice_verdict(choice, &held),
            recipe: &recipe.name,
            ingredients: recipe.ingredients.join("; "),
        })
    });
    let judged = frame(&judged.collect::<Vec<_>>())?;
    lab.save(
        "labels",
        summary(judged.clone(), &["choice", "says", "tag"]),
    )?;
    lab.save("labels-disputed", disputed(judged))?;
    lab.save("choices", summary(choices(lab)?, &["choice"]))
}

/// The verdict of every choice on every dish of the app.
fn choices(lab: &Lab) -> Result<LazyFrame> {
    let app = pack::open(&lab.settings.packed)?;
    let catalogue = &app.pipeline.catalogue;
    let judged = iproduct!(&catalogue.verdicts, &catalogue.recipes);
    let judged = judged.map(|((&choice, verdicts), recipe)| Kept {
        choice,
        verdict: verdicts[recipe.held as usize],
    });
    frame(&judged.collect_vec())
}

/// How the app judges the recipes of each `part`.
fn summary(judged: LazyFrame, part: &[&str]) -> LazyFrame {
    let part = part.iter().map(|&name| col(name)).collect_vec();
    let shares = ["Allowed", "Uncertain", "Forbidden"].map(|verdict| {
        let is = col("verdict").eq(lit(verdict));
        is.cast(DataType::Float64).mean().alias(verdict)
    });
    judged
        .group_by(part.clone())
        .agg([[len().alias("recipes")].as_slice(), &shares].concat())
        .sort_by_exprs(part, Default::default())
}

/// The recipes on which the app and the tag disagree, for reading them one by one.
fn disputed(judged: LazyFrame) -> LazyFrame {
    let sides = [("keep", "Forbidden"), ("break", "Allowed")];
    let [keep, broken] = sides.map(|(says, verdict)| {
        let says = col("says").eq(lit(says));
        says.and(col("verdict").eq(lit(verdict)))
    });
    judged.filter(keep.or(broken))
}
