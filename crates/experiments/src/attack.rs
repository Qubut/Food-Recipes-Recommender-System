//! Floods the ratings with invented people who push a few dishes, and counts who gets to see them.
//!
//! The profiles follow the bandwagon attack of Mobasher et al. (2007): each rates the most liked
//! dishes and the pushed one with full stars and hides among ratings of dishes drawn at random.

use anyhow::Result;
use food_counsellor::data::Tables;
use food_counsellor::eval::benchmark::{Judge, each};
use food_counsellor::models::baselines::{ItemKnn, ItemKnnConfig, Popular};
use food_counsellor::models::likes::{self, liked};
use food_counsellor::pack;
use itertools::{Itertools, chain, izip};
use polars::prelude::{
    DataFrame, DataType, IntoLazy, LazyFrame, PolarsError, col, concat, df, len, lit,
};
use rayon::prelude::*;

use crate::ease::Ease;
use crate::lab::{Attack, Lab, dinner};
use crate::methods::trained;

pub fn run(lab: &Lab) -> Result<()> {
    let config = &lab.config.attack;
    let targets = targets(lab, config)?;
    let names = lab.tables.recipes.clone().lazy();
    let names = names.select([col("recipe"), col("name")]);
    let named = targets.clone().lazy();
    let named = named.inner_join(names, col("recipe"), col("recipe"));
    lab.save("attack-targets", named)?;
    let sizes = chain!([&0], &config.profiles);
    let shown = sizes.map(|&profiles| {
        let known = attacked(lab, config, &targets, profiles)?;
        let run = match profiles {
            0 => "test".to_owned(),
            profiles => format!("attack-{profiles}"),
        };
        let shown = shown(lab, config, &targets, known, &run)?;
        Ok(shown.with_column(lit(profiles).alias("profiles")))
    });
    let shown: Vec<LazyFrame> = shown.collect::<Result<_>>()?;
    let part = ["method", "group", "profiles"];
    let shown = concat(shown, Default::default())?;
    lab.save("attack", shown.sort(part, Default::default()))
}

/// Dishes that few people liked, which are the easiest to push.
fn targets(lab: &Lab, config: &Attack) -> Result<DataFrame> {
    let kinds = lab.tables.recipes.clone().lazy();
    let kinds = kinds.filter(col("kind").eq(lit(config.kind.as_str())));
    let rare = liked(&lab.split.known)
        .group_by([col("recipe")])
        .agg([len().alias("likes")])
        .filter(col("likes").lt_eq(lit(config.likes)))
        .semi_join(kinds, col("recipe"), col("recipe"))
        .sort(["recipe"], Default::default())
        .collect()?;
    Ok(rare.sample_n_literal(config.targets, false, Some(true), Some(config.seed))?)
}

/// The known ratings with `profiles` invented people for each target. Each rates the favourites and
/// the random dishes the day before the last one and the target on the last, so the target follows
/// everything else in their history.
fn attacked(lab: &Lab, config: &Attack, targets: &DataFrame, profiles: u32) -> Result<DataFrame> {
    let known = &lab.split.known;
    let recipes = lab.tables.recipes.height();
    let popular = Popular::fit(known, recipes, &lab.settings.methods.popular)?;
    let favourites = izip!(0_u32.., popular.scores())
        .k_largest_by(config.favourites as usize, |a, b| a.1.total_cmp(b.1))
        .map(|(recipe, _)| recipe)
        .collect_vec();

    let first: u64 = known.column("user")?.max_reduce()?.value().try_extract()?;
    let last: i32 = known.column("date")?.max_reduce()?.value().try_extract()?;
    let numbers = |column: &str, count| Ok::<_, PolarsError>(df![column => 0..count]?.lazy());
    let accounts = targets.clone().lazy().select([col("recipe")]);
    let accounts = accounts.cross_join(numbers("profile", profiles)?, None);
    let accounts = accounts.with_row_index("place", None).select([
        (col("place").cast(DataType::UInt64) + lit(first + 1)).alias("user"),
        col("recipe"),
    ]);
    let users = accounts.clone().select([col("user")]);
    let on = |day: i32| lit(day).cast(DataType::Date).alias("date");
    let stars = lit(config.stars).cast(DataType::UInt8).alias("stars");

    let push = accounts.with_columns([stars.clone(), on(last)]);
    let bandwagon = users.clone();
    let bandwagon = bandwagon.cross_join(df!["recipe" => favourites]?.lazy(), None);
    let bandwagon = bandwagon.with_columns([stars, on(last - 1)]);
    let fillers = users.cross_join(numbers("filler", config.fillers)?, None);
    let fillers = fillers.collect()?;
    let any = |table: &DataFrame, column: &str| {
        let column = table.select([column])?;
        column.sample_n_literal(fillers.height(), true, Some(true), Some(config.seed))
    };
    let (recipes, stars) = (any(&lab.tables.recipes, "recipe")?, any(known, "stars")?);
    let fillers = fillers.hstack(recipes.columns())?.hstack(stars.columns())?;
    let fillers = fillers.lazy().with_column(on(last - 1));

    let columns = known.get_column_names_owned();
    let columns = columns.into_iter().map(col).collect_vec();
    let tables = [known.clone().lazy(), push, bandwagon, fillers];
    let tables = tables.map(|table| table.select(columns.clone()));
    Ok(concat(tables, Default::default())?.collect()?)
}

/// How often each method shows a target to somebody, after it learned from `known`.
fn shown(
    lab: &Lab,
    config: &Attack,
    targets: &DataFrame,
    known: DataFrame,
    run: &str,
) -> Result<LazyFrame> {
    let methods = &lab.settings.methods;
    let count = lab.tables.recipes.height();
    let judge = lab.judge(&known, config.people)?;
    let knn = ItemKnnConfig {
        neighbours: config.item_knn.neighbours,
        shrinkage: config.item_knn.shrinkage,
        ..methods.item_knn.clone()
    };
    let knn = ItemKnn::fit(&known, count, &knn)?;
    let likes = likes::matrix(&known, count)?;
    let ease = Ease::fit(&likes, lab.config.methods.ease.dishes, config.ridge)?;
    let taste = trained(lab, run, &known, methods.taste.seed)?;

    let popular = judge.judge(&each(|_| Ok(judge.favourites().to_vec())))?;
    let groups = popular.scores.select(["user", "group"])?;
    let knn = judge.judge(&each(|p| Ok(knn.scores(&p.likes())?.to_vec())))?;
    let ease = judge.judge(&each(|p| ease.scores(&p.likes())))?;
    let learned = judge
        .judge(&|people| taste.scores(&people.iter().map(|p| p.liked.clone()).collect_vec()))?;
    let tables = Tables {
        recipes: lab.tables.recipes.clone(),
        ratings: known,
    };
    let app = dinners(&pack::build(&lab.settings, &tables, &taste)?, &judge)?;

    let lists = [
        ("most popular", popular.lists),
        ("item kNN", knn.lists),
        ("EASE", ease.lists),
        ("learned taste", learned.lists),
        ("whole app", app),
    ];
    let pushed = targets.clone().lazy();
    let pushed = pushed.select([col("recipe"), lit(1.0).alias("pushed")]);
    let shown = lists.map(|(method, lists)| {
        lists
            .lazy()
            .select(["user", "recipe"].map(col))
            .left_join(pushed.clone(), col("recipe"), col("recipe"))
            .group_by([col("user")])
            .agg([col("pushed").sum()])
            .inner_join(groups.clone().lazy(), col("user"), col("user"))
            .group_by([col("group")])
            .agg([
                len().alias("people"),
                (col("pushed").mean() / lit(targets.height() as f64)).alias("each target"),
                col("pushed")
                    .gt(lit(0.0))
                    .cast(DataType::Float64)
                    .mean()
                    .alias("any target"),
            ])
            .with_column(lit(method).alias("method"))
    });
    Ok(concat(shown, Default::default())?)
}

/// The dishes the app offers everybody for dinner.
fn dinners(app: &assistant::Assistant, judge: &Judge) -> Result<DataFrame> {
    let day = app.defaults();
    let dinners = judge.people().par_iter().map(|person| {
        let request = dinner(&day, day.weights, person.verdicts.clone());
        let dishes = app.answer(&request)?.dishes;
        Ok(dishes
            .into_iter()
            .map(|dish| (person.user, dish.recipe))
            .collect_vec())
    });
    let dinners: Vec<Vec<(u64, u32)>> = dinners.collect::<Result<_>>()?;
    let (user, recipe): (Vec<_>, Vec<_>) = dinners.into_iter().flatten().unzip();
    Ok(df!["user" => user, "recipe" => recipe]?)
}
