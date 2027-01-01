use std::path::{Path, PathBuf};

use food_counsellor::data::{DataError, Tables};
use food_counsellor::settings::Settings;
use polars::prelude::{DataType, IntoLazy, col, df, lit};
use rstest::{fixture, rstest};
use tempfile::TempDir;

use crate::SETTINGS;

/// The casserole's course values are 97 kcal, 3.16087 g protein, 6.94262 g fat and 6.37818 g
/// carbohydrate per 100 g. Its crawl serving is twice that: 194 kcal, so 200 g, and every
/// macronutrient doubles. The ham glaze's fat is far off, so its serving is estimated.
const CRAWL_RECIPES: &str = "recipe_id,recipe_name,kcal,protein,carbohydrates,fat\n\
    10,1-2-3 Cheddar Broccoli Casserole,194.0,6.32174,12.75636,13.88524\n\
    11,1-2-3 Cherry Poke Cake,454.0,5.17722,67.8394,18.031\n\
    12,1-2-3 Cherry Poke Cake,454.0,5.17722,67.8394,18.031\n\
    13,Annette's Great Ham Glaze,100.0,1.0,1.0,999.0\n";

/// Recipes 11 and 12 are no recipes of the course.
const MATCHES: &str = "recipe_id,slug\n\
    10,1-2-3-cheddar-broccoli-casserole\n\
    13,annettes-great-ham-glaze\n";

/// Ratings by two people. Recipe 99 is unknown even to the crawl.
const CRAWL_RATINGS: &str = "user_id,recipe_id,rating,date\n\
    7,10,5,2017-04-22\n\
    8,13,2,2013-06-20\n\
    7,11,4,2017-04-22\n\
    7,99,4,2017-04-22\n";

/// Settings over the files above, and the folder that holds them.
struct Source {
    settings: Settings,
    dir: TempDir,
}

impl Source {
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    fn build(&self) -> Result<Tables, DataError> {
        Tables::build(&self.settings)
    }
}

#[fixture]
fn source() -> Source {
    let mut source = Source {
        settings: SETTINGS.clone(),
        dir: tempfile::tempdir().unwrap(),
    };
    source.settings.recipes.path = "tests/fixtures/recipes.csv".into();
    source.settings.crawl.recipes = source.write("recipes.csv", CRAWL_RECIPES);
    source.settings.crawl.ratings = source.write("ratings.csv", CRAWL_RATINGS);
    source.settings.matching.table = source.write("matches.csv", MATCHES);
    source.settings.prepared.recipes = source.dir.path().join("recipes.parquet");
    source.settings.prepared.ratings = source.dir.path().join("ratings.parquet");
    source
}

#[rstest]
fn a_serving_is_measured_when_all_nutrition_agrees_and_estimated_when_the_fat_is_off(
    source: Source,
) {
    let slugs = [
        "1-2-3-cheddar-broccoli-casserole",
        "annettes-great-ham-glaze",
    ];
    let of = slugs.map(|slug| col("slug").eq(lit(slug)));
    let [casserole, glaze] = of;
    let recipes = source.build().unwrap().recipes.lazy();
    let served = recipes
        .filter(casserole.or(glaze))
        .sort(["slug"], Default::default())
        .select([
            col("serving_source"),
            // The estimate comes from the only measured recipe.
            col("serving").round(2, Default::default()),
        ])
        .collect()
        .unwrap();
    let expected = df![
        "serving_source" => ["measured", "similar"],
        "serving" => [200.0_f32, 200.0],
    ];
    assert_eq!(served, expected.unwrap());
}

#[rstest]
#[case::gap(
    col("slug").eq(lit("1-2-3-cherry-poke-cake")).and(col("minutes").is_null()),
    1
)]
#[case::apostrophe(
    col("ingredients").list().contains(lit("confectioners' sugar"), false),
    2
)]
fn recipes_keep_their_gaps_and_apostrophes(
    source: Source,
    #[case] kept: polars::prelude::Expr,
    #[case] recipes: usize,
) {
    let table = source.build().unwrap().recipes.lazy();
    assert_eq!(table.filter(kept).collect().unwrap().height(), recipes);
}

#[rstest]
fn a_rating_of_a_recipe_without_a_match_is_left_out(source: Source) {
    let tables = source.build().unwrap();
    let joined = tables
        .ratings
        .lazy()
        .inner_join(tables.recipes.lazy(), col("recipe"), col("recipe"))
        .sort(["user"], Default::default())
        .select([
            col("user"),
            col("slug"),
            col("stars"),
            col("date").cast(DataType::String),
        ])
        .collect()
        .unwrap();
    let expected = df![
        "user" => [7_u64, 8],
        "slug" => ["1-2-3-cheddar-broccoli-casserole", "annettes-great-ham-glaze"],
        "stars" => [5_u8, 2],
        "date" => ["2017-04-22", "2013-06-20"],
    ];
    assert_eq!(joined, expected.unwrap());
}

#[rstest]
fn saved_tables_come_back_unchanged(source: Source) {
    let mut built = source.build().unwrap();
    built.save(&source.settings).unwrap();
    let loaded = Tables::load(&source.settings).unwrap();
    assert!(loaded.recipes.equals_missing(&built.recipes));
    assert!(loaded.ratings.equals_missing(&built.ratings));
}

#[rstest]
fn impossible_stars_stop_the_build(mut source: Source) {
    let bad = "user_id,recipe_id,rating,date\n7,10,9,2017-04-22\n";
    source.settings.crawl.ratings = source.write("ratings.csv", bad);
    let built = source.build();
    assert!(matches!(built, Err(DataError::Invalid { rows: 1, .. })));
}

#[rstest]
fn a_shortened_ingredient_list_stops_the_build(mut source: Source) {
    let text = std::fs::read_to_string(&source.settings.recipes.path).unwrap();
    let short = text.replacen("'fig spread', ", "", 1);
    source.settings.recipes.path = source.write("short.csv", &short);
    let built = source.build();
    assert!(matches!(built, Err(DataError::Invalid { rows: 1, .. })));
}

#[rstest]
#[case::file("list_item", "list_itme", "missing field `list_item`")]
#[case::unread("[serving]", "[serving]\nneighbors = 3", "serving.neighbors")]
fn a_misspelt_setting_is_refused(
    source: Source,
    #[case] right: &str,
    #[case] wrong: &str,
    #[case] named: &str,
) {
    let text = std::fs::read_to_string(Path::new("settings.toml")).unwrap();
    let path = source.write("settings.toml", &text.replacen(right, wrong, 1));
    let error = anyhow::Error::from(Settings::load(&path).unwrap_err());
    assert!(format!("{error:#}").contains(named), "{error:#}");
}
