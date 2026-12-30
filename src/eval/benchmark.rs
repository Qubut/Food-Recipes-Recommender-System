//! Compares the learned taste with simpler methods on what people liked later.
//!
//! Every method is fitted to the same ratings and ranks the whole catalogue. Nobody is
//! shown a dish they already rated, and a person without a past gets the popular dishes
//! from every method, because none of them knows anything about that person.

use std::collections::HashSet;

use assistant::domain::{Stars, Verdict};
use itertools::{Itertools, izip};
use polars::prelude::{
    DataFrame, DataType, IntoLazy, JoinArgs, JoinType, PolarsError, SortMultipleOptions, col,
    concat, df, lit,
};
use serde::Deserialize;

use crate::eval::evaluation::{EvaluationConfig, by_group, per_person, relevant};
use crate::models::baselines::{ItemKnn, Popular};
use crate::models::taste::Taste;
use crate::models::{Methods, ModelError, content};

/// How many people a comparison judges, which decides how long it takes and how steady its means are.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchmarkConfig {
    /// People judged per group, spread evenly over the group.
    pub people: u32,
    /// People scored together on the device.
    pub batch: usize,
}

struct Person {
    user: u64,
    liked: Vec<u32>,
    verdicts: Vec<Verdict>,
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
    let hits = relevant(past, future, evaluation).collect()?;
    let chosen = chosen(&hits, config.people)?;
    let hits = hits.lazy().join(
        chosen.clone().lazy().select([col("user")]),
        [col("user")],
        [col("user")],
        JoinArgs::new(JoinType::Semi),
    );
    let people = people(past, &chosen, methods)?;

    let count = recipes.height();
    let popular = Popular::fit(past, count, &methods.popular)?;
    let item_knn = ItemKnn::fit(past, count, &methods.item_knn)?;
    let content = content::build(recipes)?;
    let favourites = popular.scores().to_vec();
    let novelty = df![
        "recipe" => (0..count as u32).collect::<Vec<_>>(),
        "novelty" => popular.novelty().to_vec(),
    ]?;

    type Score<'a> = Box<dyn Fn(&[Person]) -> Result<Vec<Vec<f32>>, ModelError> + 'a>;
    let each = |score: &dyn Fn(&Person) -> Result<Vec<f32>, ModelError>, people: &[Person]| {
        people.iter().map(score).collect::<Result<Vec<_>, _>>()
    };
    let contenders: [(&str, Score); 4] = [
        (
            "most popular",
            Box::new(|people| Ok(vec![favourites.clone(); people.len()])),
        ),
        (
            "item kNN",
            Box::new(|people| each(&|p| Ok(item_knn.scores(&p.liked)?.to_vec()), people)),
        ),
        (
            "ingredients",
            Box::new(|people| {
                each(
                    &|p| Ok(content.scores(&p.verdicts, &methods.content)?),
                    people,
                )
            }),
        ),
        (
            "taste (BPR)",
            Box::new(|people| {
                let liked = people.iter().map(|p| p.liked.clone()).collect_vec();
                taste.scores(&liked)
            }),
        ),
    ];

    let tables = contenders
        .into_iter()
        .map(|(name, score)| {
            let lists = lists(&people, &favourites, evaluation.k, config.batch, &score)?;
            let scores = per_person(
                lists.clone().lazy(),
                hits.clone(),
                novelty.clone().lazy(),
                evaluation.k,
            )?;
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
        .collect())
}

/// The best `k` unrated dishes of each person, by place.
type Scorer<'a> = dyn Fn(&[Person]) -> Result<Vec<Vec<f32>>, ModelError> + 'a;

fn lists(
    people: &[Person],
    favourites: &[f32],
    k: u32,
    batch: usize,
    score: &Scorer,
) -> Result<DataFrame, ModelError> {
    let best = |(person, scores): (&Person, Vec<f32>)| {
        let scores = match person.liked.is_empty() {
            true => favourites,
            false => &scores,
        };
        let seen: HashSet<u32> = person.verdicts.iter().map(|v| v.recipe).collect();
        let best = izip!(0_u32.., scores)
            .filter(|(recipe, _)| !seen.contains(recipe))
            .k_largest_by(k as usize, |a, b| a.1.total_cmp(b.1).then(b.0.cmp(&a.0)));
        izip!(1_u32.., best)
            .map(|(place, (recipe, _))| (person.user, place, recipe))
            .collect_vec()
    };
    let rows = people
        .chunks(batch)
        .map(|group| Ok(izip!(group, score(group)?).flat_map(best).collect_vec()))
        .collect::<Result<Vec<_>, ModelError>>()?;
    let (user, place, recipe): (Vec<_>, Vec<_>, Vec<_>) = rows.into_iter().flatten().multiunzip();
    Ok(df!["user" => user, "place" => place, "recipe" => recipe]?)
}
