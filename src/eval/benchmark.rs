//! Compares the learned taste with simpler methods on what people liked later.
//!
//! Every method is fitted to the same ratings and ranks the whole catalogue. Nobody is
//! shown a dish they already rated, and a person without a past gets the popular dishes
//! from every method, because none of them knows anything about that person.

use assistant::domain::{Stars, Verdict};
use itertools::{Itertools, izip};
use polars::prelude::{
    DataFrame, DataType, IntoLazy, LazyFrame, PolarsError, SortMultipleOptions, col, concat, df,
    lit,
};
use rayon::prelude::*;
use serde::Deserialize;

use crate::eval::evaluation::{EvaluationConfig, by_group, per_person, relevant};
use crate::models::baselines::{ItemKnn, Popular};
use crate::models::taste::Taste;
use crate::models::{Methods, ModelError, content};

/// How many people a comparison judges, which decides how long it takes and how steady its means are.
#[derive(Debug, Clone, Deserialize)]
pub struct BenchmarkConfig {
    /// People judged per group, spread evenly over the group.
    pub people: u32,
    /// People scored together on the device.
    pub batch: usize,
}

/// Somebody who liked a dish in the judged period, as every method knows them: by what they rated
/// before it.
pub struct Person {
    pub user: u64,
    /// The liked dishes that describe the person to the taste model, latest first.
    pub liked: Vec<u32>,
    /// Every earlier rating, latest first.
    pub verdicts: Vec<Verdict>,
}

impl Person {
    /// Every dish the person liked, for the methods that have no limit on the past they read.
    pub fn likes(&self) -> Vec<u32> {
        self.verdicts.iter().filter_map(Verdict::liked).collect()
    }
}

/// A score of every dish for each of the people, by which a method ranks the catalogue.
pub type Scorer<'a> = dyn Fn(&[Person]) -> Result<Vec<Vec<f32>>, ModelError> + 'a;

/// A scorer that looks at one person at a time.
pub fn each<S>(score: S) -> impl Fn(&[Person]) -> Result<Vec<Vec<f32>>, ModelError>
where
    S: Fn(&Person) -> Result<Vec<f32>, ModelError> + Sync,
{
    move |people| people.par_iter().map(&score).collect()
}

/// The judged people of one period with the dishes to find, so that every method faces the same
/// question.
pub struct Judge {
    /// Those who liked a dish before the period come first.
    people: Vec<Person>,
    hits: LazyFrame,
    novelty: LazyFrame,
    favourites: Vec<f32>,
    k: u32,
    batch: usize,
}

/// The lists of one method (`user`, `place`, `recipe`) and the scores of each person.
pub struct Judged {
    pub lists: DataFrame,
    pub scores: DataFrame,
}

impl Judge {
    pub fn new(
        recipes: usize,
        past: &DataFrame,
        future: &DataFrame,
        methods: &Methods,
        evaluation: &EvaluationConfig,
        config: &BenchmarkConfig,
    ) -> Result<Self, ModelError> {
        let hits = relevant(past, future, evaluation).collect()?;
        let chosen = chosen(&hits, config.people)?;
        let popular = Popular::fit(past, recipes, &methods.popular)?;
        let novelty = df![
            "recipe" => (0..recipes as u32).collect::<Vec<_>>(),
            "novelty" => popular.novelty().to_vec(),
        ]?;
        Ok(Self {
            people: people(past, &chosen, methods)?,
            hits: hits
                .lazy()
                .semi_join(chosen.lazy(), col("user"), col("user")),
            novelty: novelty.lazy(),
            favourites: popular.scores().to_vec(),
            k: evaluation.k,
            batch: config.batch,
        })
    }

    /// Everybody whose lists are judged.
    pub fn people(&self) -> &[Person] {
        &self.people
    }

    /// The popularity of every dish, which stands in for the taste of a person without a past.
    pub fn favourites(&self) -> &[f32] {
        &self.favourites
    }

    /// Shows everybody the best unrated dishes by `score` and scores the lists.
    pub fn judge(&self, score: &Scorer) -> Result<Judged, ModelError> {
        let lists = self.lists(score)?;
        let scores = per_person(
            lists.clone().lazy(),
            self.hits.clone(),
            self.novelty.clone(),
            self.k,
        )?;
        Ok(Judged { lists, scores })
    }

    fn lists(&self, score: &Scorer) -> Result<DataFrame, ModelError> {
        let best = |(person, mut scores): (&Person, Vec<f32>)| {
            let rated = person.verdicts.iter();
            rated.for_each(|rated| scores[rated.recipe as usize] = f32::NEG_INFINITY);
            let best = izip!(0_u32.., scores).k_largest_by(self.k as usize, |a, b| {
                a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))
            });
            izip!(1_u32.., best)
                .map(|(place, (recipe, _))| (person.user, place, recipe))
                .collect_vec()
        };
        // Nobody without a liked dish is asked about: they all see the popular dishes.
        let known = self
            .people
            .partition_point(|person| !person.liked.is_empty());
        let (known, new) = self.people.split_at(known);
        let rows = known
            .chunks(self.batch)
            .map(|group| {
                let scores = score(group)?;
                let rows = group.par_iter().zip(scores).flat_map_iter(best);
                Ok(rows.collect::<Vec<_>>())
            })
            .collect::<Result<Vec<_>, ModelError>>()?;
        let popular = new
            .par_iter()
            .map(|person| (person, self.favourites.clone()));
        let popular: Vec<_> = popular.flat_map_iter(best).collect();
        let (user, place, recipe): (Vec<_>, Vec<_>, Vec<_>) =
            rows.into_iter().flatten().chain(popular).multiunzip();
        Ok(df!["user" => user, "place" => place, "recipe" => recipe]?)
    }
}

/// Mean scores per method and group for what people liked in `future`, given `past`.
pub fn compare(
    recipes: &DataFrame,
    past: &DataFrame,
    future: &DataFrame,
    taste: &Taste,
    methods: &Methods,
    evaluation: &EvaluationConfig,
    config: &BenchmarkConfig,
) -> Result<DataFrame, ModelError> {
    let count = recipes.height();
    let judge = Judge::new(count, past, future, methods, evaluation, config)?;
    let item_knn = ItemKnn::fit(past, count, &methods.item_knn)?;
    let content = content::build(recipes)?;
    let contenders: [(&str, Box<Scorer>); 4] = [
        (
            "most popular",
            Box::new(each(|_| Ok(judge.favourites().to_vec()))),
        ),
        (
            "item kNN",
            Box::new(each(|p| Ok(item_knn.scores(&p.likes())?.to_vec()))),
        ),
        (
            "ingredients",
            Box::new(each(|p| Ok(content.scores(&p.verdicts, &methods.content)?))),
        ),
        (
            "taste (BPR)",
            Box::new(|people| taste.scores(&people.iter().map(|p| p.liked.clone()).collect_vec())),
        ),
    ];
    let tables = contenders
        .into_iter()
        .map(|(name, score)| {
            let Judged { lists, scores } = judge.judge(&score)?;
            let covered = lists.column("recipe")?.n_unique()? as f64 / count as f64;
            Ok(by_group(scores)
                .with_columns([lit(name).alias("method"), lit(covered).alias("coverage")]))
        })
        .collect::<Result<Vec<_>, ModelError>>()?;
    Ok(concat(tables, Default::default())?
        .sort(
            ["group", "ndcg"],
            SortMultipleOptions::default().with_order_descending_multi([false, true]),
        )
        .collect()?)
}

/// An evenly spread selection of the judged people of every group.
fn chosen(hits: &DataFrame, per_group: u32) -> Result<DataFrame, PolarsError> {
    hits.clone()
        .lazy()
        .select([col("user"), col("group")])
        .unique(None, Default::default())
        .sort(["group", "user"], Default::default())
        .with_row_index("place", None)
        .with_columns([
            (col("place") - col("place").min().over([col("group")])?).alias("place"),
            polars::prelude::len().over([col("group")])?.alias("size"),
        ])
        .filter(
            (col("place").cast(DataType::UInt64) * lit(per_group as u64) % col("size"))
                .lt(lit(per_group as u64)),
        )
        .select([col("user"), col("group")])
        .collect()
}

fn people(
    known: &DataFrame,
    chosen: &DataFrame,
    methods: &Methods,
) -> Result<Vec<Person>, PolarsError> {
    let table = chosen
        .clone()
        .lazy()
        .left_join(known.clone().lazy(), col("user"), col("user"))
        .sort(
            ["user", "date", "recipe"],
            SortMultipleOptions::default().with_order_descending_multi([false, true, false]),
        )
        .collect()?;
    let rows = izip!(
        table.column("user")?.u64()?.into_no_null_iter(),
        table.column("recipe")?.u32()?.iter(),
        table.column("stars")?.u8()?.iter(),
    );
    Ok(rows
        .chunk_by(|row| row.0)
        .into_iter()
        .map(|(user, rows)| {
            let verdicts = rows
                .filter_map(|(_, recipe, stars)| {
                    Some(Verdict {
                        recipe: recipe?,
                        stars: Stars::try_new(stars?).ok()?,
                    })
                })
                .collect_vec();
            Person {
                user,
                liked: methods.taste.history(&verdicts),
                verdicts,
            }
        })
        .sorted_by_key(|person| person.liked.is_empty())
        .collect())
}
