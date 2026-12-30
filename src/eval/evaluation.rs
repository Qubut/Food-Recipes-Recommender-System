//! Judges ranked lists against what people rated later. The same two dates separate past from
//! future for everybody.

use periods::{Period, period};
use polars::prelude::{
    BooleanChunked, ChunkQuantile, DataFrame, DataType, Expr, IntoLazy, JoinArgs, JoinType,
    LazyFrame, PolarsResult, QuantileMethod, RankMethod, RankOptions, col, len, lit, when,
};
use serde::Deserialize;

use crate::models::likes::liked;

/// Where the past ends, and how a list is judged against what came after.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationConfig {
    /// Share of all ratings that lies before the validation period.
    pub train_share: f64,
    /// Share of all ratings that lies before the test period.
    pub known_share: f64,
    /// Length of a judged list: the number of dishes the supermarket view shows.
    pub k: u32,
    /// Past ratings from which a person counts as active.
    pub active_from: u32,
}

/// Ratings before, between and after the two cut dates. No date is in two parts.
#[derive(Debug, Clone)]
pub struct Split {
    pub train: DataFrame,
    pub validation: DataFrame,
    /// Everything before the test period: training and validation together.
    pub known: DataFrame,
    pub test: DataFrame,
}

impl Split {
    /// Cuts at the dates below which the configured shares of all ratings lie.
    pub fn by_time(ratings: &DataFrame, config: &EvaluationConfig) -> PolarsResult<Self> {
        let ratings = ratings
            .select(["user", "recipe", "stars", "date"])?
            .sort(["date", "user", "recipe"], Default::default())?;
        let days = ratings.column("date")?.cast(&DataType::Int32)?;
        let days = days.i32()?;
        let from = |share| -> PolarsResult<i32> {
            let day = days.quantile(share, QuantileMethod::Lower)?;
            Ok(day.unwrap_or_default() as i32)
        };
        let (validation, test) = (from(config.train_share)?, from(config.known_share)?);
        let part = |wanted| {
            let days = days.into_no_null_iter();
            let rows: BooleanChunked = days
                .map(|day| period(day, validation, test) == wanted)
                .collect();
            ratings.filter(&rows)
        };
        let (train, validation) = (part(Period::Train)?, part(Period::Validation)?);
        Ok(Self {
            known: train.vstack(&validation)?,
            train,
            validation,
            test: part(Period::Test)?,
        })
    }
}

/// Pairs of `user` and `recipe` that count as hits, with the `group` the person's past
/// puts them in. Dishes already rated in the past are not hits, since no list repeats them.
pub fn relevant(past: &DataFrame, future: &DataFrame, config: &EvaluationConfig) -> LazyFrame {
    let past = past.clone().lazy();
    let history = past
        .clone()
        .group_by([col("user")])
        .agg([len().alias("past")]);
    let seen = past.select(pair());
    liked(future)
        .select(pair())
        .unique(None, Default::default())
        .join(seen, pair(), pair(), JoinArgs::new(JoinType::Anti))
        .left_join(history, col("user"), col("user"))
        .with_column(
            when(col("past").is_null())
                .then(lit("no past"))
                .when(col("past").lt(config.active_from))
                .then(lit("few ratings"))
                .otherwise(lit("active"))
                .alias("group"),
        )
        .select([col("user"), col("recipe"), col("group")])
}

/// Key of a judged pair, shared by every join on it.
fn pair() -> [Expr; 2] {
    [col("user"), col("recipe")]
}

/// Discounted worth of one hit, used for the list and for the best possible list.
fn gain(place: Expr) -> Expr {
    lit(1.0) / (place.cast(DataType::Float64) + lit(1.0)).log(lit(2.0))
}

/// Scores lists of `user`, `place` (from one) and `recipe` per person. Someone with hits
/// but no list scores zero, so a method cannot look better by staying silent.
pub fn per_person(
    lists: LazyFrame,
    relevant: LazyFrame,
    novelty: LazyFrame,
    k: u32,
) -> PolarsResult<DataFrame> {
    let lists = lists.filter(col("place").lt_eq(k));
    let place = col("recipe")
        .rank(
            RankOptions {
                method: RankMethod::Ordinal,
                descending: false,
            },
            None,
        )
        .over([col("user")])?;
    let ideal = relevant
        .clone()
        .with_column(place.alias("ideal"))
        .group_by([col("user"), col("group")])
        .agg([
            gain(col("ideal").filter(col("ideal").lt_eq(k)))
                .sum()
                .alias("best"),
            len().alias("hits_possible"),
        ]);
    let found = lists
        .clone()
        .join(relevant, pair(), pair(), JoinArgs::new(JoinType::Inner))
        .group_by([col("user")])
        .agg([
            gain(col("place")).sum().alias("gained"),
            len().alias("hits"),
        ]);
    let surprise = lists
        .left_join(novelty, col("recipe"), col("recipe"))
        .group_by([col("user")])
        .agg([col("novelty").mean()]);
    ideal
        .left_join(found, col("user"), col("user"))
        .left_join(surprise, col("user"), col("user"))
        .select([
            col("user"),
            col("group"),
            (col("gained").fill_null(lit(0.0)) / col("best")).alias("ndcg"),
            (col("hits").fill_null(lit(0)).cast(DataType::Float64) / col("hits_possible"))
                .alias("recall"),
            col("novelty"),
        ])
        .sort(["user"], Default::default())
        .collect()
}

/// Averages the scores within each group.
pub fn by_group(scores: DataFrame) -> LazyFrame {
    scores.lazy().group_by([col("group")]).agg([
        len().alias("people"),
        col("ndcg").mean(),
        col("recall").mean(),
        col("novelty").mean(),
    ])
}
