//! What a food holds that a recipe mentions but the knowledge tables do not know.
//!
//! The ingredient lists of the course leave out foods that the dish then uses, such as the couscous
//! of a couscous salad. The recipes of food.com say which words are foods. What such a food holds
//! comes from the allergens and the meat that producers declare to Open Food Facts and, for the
//! animals of the sea, from the food list of the US Department of Agriculture.

use std::collections::BTreeMap;
use std::path::PathBuf;

use filtering::Class;
use ingredients::{POSSIBLE, SOLD, fold};
use itertools::{Itertools, chain};
use polars::prelude::{
    DataFrame, ExplodeOptions, Expr, IntoLazy, JoinArgs, JoinType, LazyFrame, PolarsResult,
    SortMultipleOptions, UnionArgs, UnpivotArgsDSL, col, cols, concat, concat_list, concat_str,
    element, len, lit,
};
use serde::Deserialize;

use super::courses::recipes;
use super::{csv, parquet};

/// Where the foods come from and when a name counts as holding a class.
#[derive(Debug, Clone, Deserialize)]
pub struct MentionConfig {
    /// The table that is written.
    pub table: PathBuf,
    /// The recipes of food.com, whose ingredients say which words are foods.
    pub foods: PathBuf,
    /// The product table of Open Food Facts.
    pub products: PathBuf,
    /// The food list of the US Department of Agriculture.
    pub animals: PathBuf,
    /// Recipes that name an ingredient before it counts as a food.
    pub recipes: u32,
    /// Products of a name before they say anything about it.
    pub fewest: u32,
    /// Words of the longest food name.
    pub words: i64,
    /// Share of the products of a name that declare an allergen, above which it may hold it. Also
    /// the share of the recipes with a word in their directions that list it, above which it is food.
    pub typical: f64,
    /// The allergens of Open Food Facts that each class goes by.
    pub allergens: BTreeMap<Class, Vec<String>>,
    /// The ingredients of Open Food Facts that each class of meat goes by.
    pub meats: BTreeMap<Class, Vec<String>>,
    /// The first words of the food list that each class goes by: "Fish, grouper, raw".
    pub groups: BTreeMap<Class, Vec<String>>,
}

const EXPLODE: ExplodeOptions = ExplodeOptions {
    empty_as_null: false,
    keep_nulls: false,
};

/// The `phrase`, the `class` and the `status` of every food name that may hold a class.
///
/// "Stir in the chili" means the pepper, and a tin sold as "Chili" holds beef. What is in products
/// of exactly that name therefore counts only for an ingredient.
pub fn mentions(config: &MentionConfig) -> PolarsResult<DataFrame> {
    let name = || fold(named("text"));
    // A "whole wheat couscous" is also a couscous, so a product counts for every ending of its name.
    let ending = |words: i64| {
        let words = name().str().split(lit(" ")).list().tail(lit(words));
        words.list().join(lit(" "), false)
    };
    let endings = concat_list((1..=config.words).map(ending).collect_vec())?;
    let whole = concat_list([name()])?;
    let declared = products(config, endings, "allergens_tags", &config.allergens)?;
    let sold = products(config, whole, "ingredients_tags", &config.meats)?;
    let holds = concat([declared, animals(config)?], UnionArgs::default())?;

    let listed = listed(config)?;
    let holds = holds.semi_join(foods(config, &listed)?, col("phrase"), col("phrase"));
    let sold = sold.semi_join(listed.lazy(), col("phrase"), col("phrase"));
    let status = |facts: LazyFrame, status| facts.with_column(lit(status).alias("status"));
    concat(
        [status(holds, POSSIBLE), status(sold, SOLD)],
        UnionArgs::default(),
    )?
    .unique(None, Default::default())
    .sort(
        ["phrase", "class", "status"],
        SortMultipleOptions::default(),
    )
    .collect()
}

/// A field of the name of a product: its `text` or its `lang`.
fn named(field: &str) -> Expr {
    col("product_name").struct_().field_by_name(field)
}

/// The text with a space on both sides of every word, so that neighbouring names can both match.
fn spaced(text: Expr) -> Expr {
    let text = text.str().replace_all(lit(" "), lit("  "), true);
    concat_str([lit(" "), text, lit(" ")], "", false)
}

/// The `phrase` of every ingredient that several recipes list.
fn listed(config: &MentionConfig) -> PolarsResult<DataFrame> {
    recipes(&config.foods)?
        .explode(cols(["ingredients"]), EXPLODE)
        .group_by([fold(col("ingredients")).alias("phrase")])
        .agg([len().alias("recipes")])
        .filter(col("recipes").gt_eq(lit(config.recipes)))
        .select([col("phrase")])
        .collect()
}

/// The ingredients among `listed` that also mean a food in the directions. Directions that say
/// "cake" mostly mean a cake pan, and directions that say "couscous" mean food, which shows in how
/// often the recipe also lists the word.
fn foods(config: &MentionConfig, listed: &DataFrame) -> PolarsResult<LazyFrame> {
    let recipes = recipes(&config.foods)?.with_row_index("recipe", None);
    let phrases = listed
        .clone()
        .lazy()
        .sort_by_exprs(
            [col("phrase").str().len_bytes()],
            SortMultipleOptions::default().with_order_descending(true),
        )
        .select([spaced(col("phrase"))])
        .collect()?;
    let phrases = lit(phrases.columns()[0].as_materialized_series().clone()).implode(true);

    // The first pattern that fits wins, so the longest name does: a pasta shell is no shell.
    let found = |text: Expr| {
        let text = spaced(fold(text)).str();
        let found = text.extract_many(phrases.clone(), false, false, true);
        let name = element().str().strip_chars(lit(" "));
        let name = name.str().replace_all(lit("  "), lit(" "), true);
        found.list().eval(name.unique())
    };
    let phrases_of = |names: Expr| {
        let recipes = recipes.clone();
        let names = recipes.select([col("recipe"), names.alias("phrase")]);
        names.explode(cols(["phrase"]), EXPLODE)
    };

    // A recipe that lists a "grouper fillet" also calls it "the grouper" afterwards.
    let start = |words: i64| {
        let words = fold(col("ingredients"))
            .str()
            .split(lit(" "))
            .list()
            .head(lit(words));
        words.list().join(lit(" "), false)
    };
    let starts = concat_list((1..=config.words).map(start).collect_vec())?;
    let starts = recipes
        .clone()
        .explode(cols(["ingredients"]), EXPLODE)
        .select([col("recipe"), starts.alias("phrase")])
        .explode(cols(["phrase"]), EXPLODE);
    let whole = found(col("ingredients").list().join(lit(" | "), true));
    let listed = concat([phrases_of(whole), starts], UnionArgs::default())?
        .unique(None, Default::default())
        .with_column(lit(1.0).alias("listed"));
    let both = [col("recipe"), col("phrase")];
    Ok(phrases_of(found(col("steps")))
        .join(listed, both.clone(), both, JoinArgs::new(JoinType::Left))
        .group_by([col("phrase")])
        .agg([col("listed").fill_null(lit(0.0)).mean()])
        .filter(col("listed").gt(lit(config.typical))))
}

/// The `phrase` and the `class` of every name whose products mostly carry one of the codes of the
/// class in the column `tags`. `names` lists the names that a product counts for.
fn products(
    config: &MentionConfig,
    names: Expr,
    tags: &str,
    codes: &BTreeMap<Class, Vec<String>>,
) -> PolarsResult<LazyFrame> {
    let carries = codes.iter().map(|(class, codes)| {
        let codes = codes
            .iter()
            .map(|code| col(tags).list().contains(lit(code.as_str()), true));
        let carried = codes.reduce(Expr::or).unwrap_or(lit(false));
        carried.alias(class.to_string())
    });
    let classes = codes.keys().map(ToString::to_string);
    let classes = cols(classes.collect_vec());
    Ok(parquet(&config.products)?
        .filter(col("ingredients_n").gt(lit(0)))
        .select(chain!([col("product_name")], carries).collect_vec())
        .explode(cols(["product_name"]), EXPLODE)
        .filter(named("lang").eq(lit("en")))
        .with_column(names.list().eval(element().unique()).alias("phrase"))
        .explode(cols(["phrase"]), EXPLODE)
        .group_by([col("phrase")])
        .agg([len().alias("products"), classes.clone().as_expr().mean()])
        .filter(col("products").gt_eq(lit(config.fewest)))
        .unpivot(UnpivotArgsDSL {
            on: Some(classes),
            index: cols(["phrase"]),
            variable_name: Some("class".into()),
            value_name: Some("share".into()),
        })
        .filter(col("share").gt(lit(config.typical)))
        .select([col("phrase"), col("class")]))
}

/// The `phrase` and the `class` of every animal that the food list names after its group.
fn animals(config: &MentionConfig) -> PolarsResult<LazyFrame> {
    let foods = csv(&config.animals)?;
    let groups = config.groups.iter().flat_map(|(class, groups)| {
        groups.iter().map(|group| {
            let part = |place| {
                let parts = col("description").str().split(lit(", "));
                parts.list().get(lit(place), true)
            };
            let named = [
                fold(part(1)).alias("phrase"),
                lit(class.to_string()).alias("class"),
            ];
            let of_group = part(0).eq(lit(group.as_str())).and(part(1).is_not_null());
            foods.clone().filter(of_group).select(named)
        })
    });
    concat(groups.collect_vec(), UnionArgs::default())
}
