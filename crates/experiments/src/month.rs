//! Cooks dinner with the app for a month and counts what a household notices: what it buys, what
//! spoils, how long it stands in the kitchen, how far the meal is from its energy, and how often it
//! eats the same.
//!
//! Every household cooks the first dish of the list. What is missing gets bought and is enough for
//! several dinners, and what is past its time gets thrown away.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use assistant::Assistant;
use assistant::domain::{Eaten, Request, Verdict};
use food_counsellor::eval::benchmark::Person;
use food_counsellor::pack;
use itertools::{Itertools, chain, iproduct};
use polars::prelude::{LazyFrame, col, cols, len};
use rayon::prelude::*;
use serde::Serialize;

use crate::lab::{Household, Lab, dinner, frame};

/// A food at home.
struct Food {
    days: u32,
    /// Dinners it is still enough for.
    dinners: u32,
}

/// What one evening costs and gives.
#[derive(Serialize)]
struct Evening<'a> {
    household: &'a str,
    lasts: u32,
    user: u64,
    dish: u32,
    bought: u32,
    thrown_away: u32,
    minutes: Option<f32>,
    /// Kilocalories the portion is off the dinner's share of the day.
    kcal_off: f32,
    /// Likeness to the most similar dinner of the last days, by ingredients.
    repeated: f32,
}

/// A household in the middle of its month.
struct Kitchen<'a> {
    app: &'a Assistant,
    household: &'a str,
    wishes: &'a Household,
    user: u64,
    verdicts: &'a [Verdict],
    lasts: u32,
    recent: u32,
    fridge: BTreeMap<String, Food>,
    eaten: Vec<Eaten>,
}

pub fn run(lab: &Lab) -> Result<()> {
    let (settings, config) = (&lab.settings, &lab.config.month);
    let app = pack::open(&settings.packed)?;
    let judge = lab.judge(&lab.split.known, config.people)?;
    let known = |person: &&Person| person.liked.len() >= settings.pipeline.switch_at;
    let people = judge.people().iter().filter(known).collect_vec();

    let months = iproduct!(&config.households, &config.lasts, people).collect_vec();
    let months = months
        .into_par_iter()
        .flat_map_iter(|((household, wishes), &lasts, person)| {
            let mut kitchen = Kitchen {
                app: &app,
                household,
                wishes,
                user: person.user,
                verdicts: &person.verdicts,
                lasts,
                recent: config.recent,
                fridge: BTreeMap::new(),
                eaten: Vec::new(),
            };
            (0..config.evenings).map(move |_| kitchen.evening())
        });
    let evenings = months.collect::<Result<Vec<_>>>()?;
    lab.save("month", summary(lab, frame(&evenings)?))
}

impl<'a> Kitchen<'a> {
    /// Asks the app for dinner, cooks it, buys what is missing, and lets a day pass.
    fn evening(&mut self) -> Result<Evening<'a>> {
        let answer = self.app.answer(&self.request())?;
        let dish = answer.dishes.first().context("the app offers no dinner")?;
        let recent = self.eaten.iter().filter(|eaten| eaten.days <= self.recent);
        let recent = recent.map(|eaten| eaten.recipe).collect_vec();
        let content = &self.app.pipeline.content;
        let alike = content.similarity(dish.recipe, &recent)?;
        let day = &self.app.pipeline.day;
        let target = day.targets(&self.request()).kcal.unwrap_or_default();

        self.cook(dish.stock.iter().map(|food| &food.name));
        self.buy(&dish.missing);
        let eaten = Eaten {
            recipe: dish.recipe,
            days: 0,
        };
        self.eaten.push(eaten);
        Ok(Evening {
            household: self.household,
            lasts: self.lasts,
            user: self.user,
            dish: dish.recipe,
            bought: dish.missing.len() as u32,
            thrown_away: self.sleep(),
            minutes: dish.minutes,
            kcal_off: (dish.portion_kcal - target).abs(),
            repeated: alike.into_iter().fold(0.0, f32::max),
        })
    }

    fn request(&self) -> Request {
        let told = u32::from(self.wishes.ages);
        let fridge = self.fridge.iter();
        let day = &self.app.pipeline.day.defaults;
        Request {
            pantry: fridge
                .map(|(name, food)| (name.clone(), food.days * told))
                .collect(),
            eaten: self.eaten.clone(),
            ..dinner(day, self.wishes.weights, self.verdicts.to_vec())
        }
    }

    fn cook<'b>(&mut self, used: impl Iterator<Item = &'b String>) {
        for name in used {
            self.fridge
                .entry(name.clone())
                .and_modify(|food| food.dinners -= 1);
        }
    }

    /// Puts what is left of each purchase into the fridge, after tonight's dinner.
    fn buy(&mut self, missing: &[String]) {
        let dinners = self.lasts - 1;
        let bought = missing.iter().cloned();
        self.fridge
            .extend(bought.map(|name| (name, Food { days: 0, dinners })));
    }

    /// Makes everything a day older and returns how many foods spoiled before they were used up.
    fn sleep(&mut self) -> u32 {
        self.eaten.iter_mut().for_each(|eaten| eaten.days += 1);
        self.fridge.values_mut().for_each(|food| food.days += 1);
        self.fridge.retain(|_, food| food.dinners > 0);
        let before = self.fridge.len();
        let catalogue = &self.app.pipeline.catalogue;
        let good = |name: &str, food: &Food| {
            let left = catalogue.days_left(name, food.days);
            left.is_none_or(|left| left >= 0)
        };
        self.fridge.retain(|name, food| good(name, food));
        (before - self.fridge.len()) as u32
    }
}

/// What a month comes to for the average person of each kind of household.
fn summary(lab: &Lab, evenings: LazyFrame) -> LazyFrame {
    let household = ["household", "lasts"].map(col);
    let month = ["household", "lasts", "user"].map(col);
    let summed = ["bought", "thrown_away"];
    let averaged = ["minutes", "kcal_off", "repeated"];
    let counted = chain!(summed, averaged, ["dishes"]).collect_vec();
    let margins = counted.iter();
    let margins = margins.map(|name| lab.margin(name).alias(format!("± {name}")));
    let means = [
        len().alias("people"),
        cols(counted.clone()).as_expr().mean(),
    ];
    evenings
        .group_by(month)
        .agg([
            cols(summed).as_expr().sum(),
            cols(averaged).as_expr().mean(),
            col("dish").n_unique().alias("dishes"),
        ])
        .group_by(household.clone())
        .agg(chain!(means, margins).collect_vec())
        .sort_by_exprs(household, Default::default())
}
