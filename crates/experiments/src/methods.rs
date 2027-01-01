//! Chooses the settings of the simpler methods on the validation period, judges every method on
//! everybody who liked a dish in the test period, and says how sure each difference is.

use std::collections::BTreeMap;

use anyhow::Result;
use food_counsellor::eval::benchmark::{BenchmarkConfig, Judge, Judged, Scorer, each};
use food_counsellor::models::baselines::{ItemKnn, ItemKnnConfig};
use food_counsellor::models::taste::{Taste, TasteConfig};
use food_counsellor::models::{content, likes};
use food_counsellor::rules::rows;
use itertools::{Itertools, chain, iproduct, izip};
use polars::prelude::{
    DataFrame, DataType, IntoLazy, JoinArgs, JoinType, LazyFrame, col, cols, concat, len, lit, when,
};
use serde::Deserialize;

use crate::ease::Ease;
use crate::lab::Lab;

/// The method the app uses, which every other one is held against.
const OURS: &str = "ours";

/// The lists of some methods and the scores of each person.
type Tables = (LazyFrame, LazyFrame);

pub fn run(lab: &Lab) -> Result<()> {
    let (split, config) = (&lab.split, &lab.config.methods);
    let tuning = Trial {
        period: "validation",
        past: &split.train,
        future: &split.validation,
        people: config.tuning_people,
        seeds: &config.seeds[..1],
        tried: &|_, _| true,
    };
    let tuned = judged(lab, &tuning)?;
    let best = best(tuned.1.clone())?;
    let test = Trial {
        period: "test",
        past: &split.known,
        future: &split.test,
        people: u32::MAX,
        seeds: &config.seeds,
        tried: &|method, setting| best[method] == setting,
    };
    let test = judged(lab, &test)?;
    let compared = against_ours(lab, test.1.clone());
    let (lists, scores) = joined([Ok(tuned), Ok(test)].into_iter())?;
    lab.save("methods", summary(lab, lists, scores))?;
    lab.save("compared", compared)
}

/// The setting of each method with the highest mean over the judged people.
fn best(scores: LazyFrame) -> Result<BTreeMap<String, String>> {
    #[derive(Deserialize)]
    struct Setting {
        method: String,
        setting: String,
    }
    let settings = scores
        .group_by(["method", "setting"].map(col))
        .agg([col("ndcg").mean()])
        .sort(["ndcg"], Default::default())
        .select(["method", "setting"].map(col))
        .collect()?;
    let settings: Vec<Setting> = rows(&settings)?;
    // The last one of a method stays.
    let settings = settings.into_iter().map(|best| (best.method, best.setting));
    Ok(settings.collect())
}

fn joined(tables: impl Iterator<Item = Result<Tables>>) -> Result<Tables> {
    let tables: Vec<Tables> = tables.collect::<Result<_>>()?;
    let (lists, scores): (Vec<_>, Vec<_>) = tables.into_iter().unzip();
    Ok((
        concat(lists, Default::default())?,
        concat(scores, Default::default())?,
    ))
}

/// One period in which the methods are judged.
struct Trial<'a> {
    period: &'a str,
    /// What the methods learn from.
    past: &'a DataFrame,
    future: &'a DataFrame,
    /// People of each group.
    people: u32,
    seeds: &'a [u64],
    /// Whether a setting of a simpler method takes part.
    tried: &'a dyn Fn(&str, &str) -> bool,
}

/// Every method fitted to the past of the trial and judged on its future.
fn judged(lab: &Lab, trial: &Trial) -> Result<Tables> {
    let (settings, config) = (&lab.settings, &lab.config.methods);
    let (methods, count) = (&settings.methods, lab.tables.recipes.height());
    let (period, past) = (trial.period, trial.past);
    let people = BenchmarkConfig {
        people: trial.people,
        ..settings.benchmark.clone()
    };
    let evaluation = &settings.evaluation;
    let judge = Judge::new(count, past, trial.future, methods, evaluation, &people)?;
    let named = |judged: Judged, method: &str, setting: String| {
        println!("{period}: {method} {setting}");
        let name = |table: DataFrame| {
            table.lazy().with_columns([
                lit(period).alias("period"),
                lit(method).alias("method"),
                lit(setting.clone()).alias("setting"),
            ])
        };
        Ok((name(judged.lists), name(judged.scores)))
    };
    let content = content::build(&lab.tables.recipes)?;
    let likes = likes::matrix(past, count)?;

    let popular = each(|_| Ok(judge.favourites().to_vec()));
    let ingredients = each(|p| Ok(content.scores(&p.verdicts, &methods.content)?));
    let simple: [(&str, &Scorer); 2] = [("most popular", &popular), ("ingredients", &ingredients)];
    let simple = simple.into_iter();
    let simple = simple.map(|(method, score)| named(judge.judge(score)?, method, String::new()));

    let knn = iproduct!(&config.item_knn.neighbours, &config.item_knn.shrinkages);
    let knn = knn.map(|(&neighbours, &shrinkage)| {
        let setting = format!("{neighbours} neighbours, shrinkage {shrinkage}");
        (setting, neighbours, shrinkage)
    });
    let knn = knn.filter(|(setting, ..)| (trial.tried)("item kNN", setting));
    let knn = knn.map(|(setting, neighbours, shrinkage)| {
        let config = ItemKnnConfig {
            neighbours,
            shrinkage,
            ..methods.item_knn.clone()
        };
        let knn = ItemKnn::fit(past, count, &config)?;
        let judged = judge.judge(&each(|p| Ok(knn.scores(&p.likes())?.to_vec())))?;
        named(judged, "item kNN", setting)
    });
    let ease = config.ease.ridges.iter();
    let ease = ease.map(|&ridge| (format!("ridge {ridge}"), ridge));
    let ease = ease.filter(|(setting, _)| (trial.tried)("EASE", setting));
    let ease = ease.map(|(setting, ridge)| {
        let ease = Ease::fit(&likes, config.ease.dishes, ridge)?;
        let judged = judge.judge(&each(|p| ease.scores(&p.likes())))?;
        named(judged, "EASE", setting)
    });
    let learned = trial.seeds.iter().map(|&seed| {
        let taste = trained(lab, period, past, seed)?;
        let learned: &Scorer =
            &|people| taste.scores(&people.iter().map(|p| p.liked.clone()).collect_vec());
        // The app reads the ingredients of somebody's dishes until it knows enough of them.
        let ours: &Scorer = &|people| {
            let scores = izip!(people, learned(people)?, ingredients(people)?);
            let known = settings.pipeline.switch_at;
            let ours =
                scores.map(
                    |(person, learned, ingredients)| match person.liked.len() < known {
                        true => ingredients,
                        false => learned,
                    },
                );
            Ok(ours.collect())
        };
        let judged = [(OURS, ours), ("learned taste", learned)];
        let judged = judged.into_iter();
        joined(
            judged
                .map(|(method, score)| named(judge.judge(score)?, method, format!("seed {seed}"))),
        )
    });
    joined(chain!(simple, knn, ease, learned))
}

/// The learned taste of one seed. It is trained once and read from the folder of runs after that,
/// so delete the folder after a change to the settings of the model.
pub fn trained(lab: &Lab, period: &str, past: &DataFrame, seed: u64) -> Result<Taste> {
    let (settings, count) = (&lab.settings, lab.tables.recipes.height());
    let config = TasteConfig {
        seed,
        ..settings.methods.taste.clone()
    };
    let runs = settings.model.runs.join("experiments");
    let weights = runs.join(format!("{period}-{seed}.bpk"));
    if !weights.exists() {
        let popular = &settings.methods.popular;
        let validation = &lab.split.validation;
        config
            .train(past, validation, count, popular, &runs, config.epochs)?
            .save(&weights)?;
    }
    Ok(config.load(count, &weights)?)
}

fn summary(lab: &Lab, lists: LazyFrame, scores: LazyFrame) -> LazyFrame {
    let recipes = lab.tables.recipes.height() as f64;
    let part = ["period", "group", "method", "setting"].map(col);
    let person = ["user", "period"].map(col);
    let groups = scores.clone().select(["user", "period", "group"].map(col));
    let groups = groups.unique(None, Default::default());
    let shown = lists
        .join(
            groups,
            person.clone(),
            person,
            JoinArgs::new(JoinType::Inner),
        )
        .group_by(part.clone())
        .agg([(col("recipe").n_unique().cast(DataType::Float64) / lit(recipes)).alias("coverage")]);
    scores
        .group_by(part.clone())
        .agg([
            len().alias("people"),
            cols(["ndcg", "recall", "novelty"]).as_expr().mean(),
            lab.margin("ndcg").alias("margin"),
        ])
        .join(
            shown,
            part.clone(),
            part.clone(),
            JoinArgs::new(JoinType::Inner),
        )
        .sort_by_exprs(part, Default::default())
}

/// The mean advantage of the app's method over every other one on the same people. A person counts
/// with the mean over the seeds, so luck in training does not count as an advantage.
fn against_ours(lab: &Lab, scores: LazyFrame) -> LazyFrame {
    let seeded = col("setting").str().starts_with(lit("seed"));
    let one = when(seeded)
        .then(lit("mean of the seeds"))
        .otherwise(col("setting"));
    let person = ["period", "group", "user"].map(col);
    let setting = ["method", "setting"].map(col);
    let part = ["period", "group", "method", "setting"].map(col);
    let scores = scores
        .with_column(one.alias("setting"))
        .group_by([person.as_slice(), &setting].concat())
        .agg([col("ndcg").mean()]);
    let is_ours = || col("method").eq(lit(OURS));
    let ours = scores.clone().filter(is_ours());
    let ours = ours.select([person.as_slice(), &[col("ndcg").alias(OURS)]].concat());
    scores
        .filter(is_ours().not())
        .join(ours, person.clone(), person, JoinArgs::new(JoinType::Inner))
        .with_column((col(OURS) - col("ndcg")).alias("ahead"))
        .group_by(part.clone())
        .agg([
            len().alias("people"),
            cols([OURS, "ndcg", "ahead"]).as_expr().mean(),
            lab.margin("ahead").alias("margin"),
        ])
        .sort_by_exprs(part, Default::default())
}
