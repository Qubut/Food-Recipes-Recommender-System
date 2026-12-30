use std::path::Path;

use food_counsellor::data::{DataError, Tables};
use food_counsellor::settings::Settings;
use polars::prelude::*;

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

/// The serving of a recipe by its slug, and whether it was measured.
fn serving_of(recipes: &DataFrame, slug: &str) -> (f32, String) {
    let row = recipes
        .clone()
        .lazy()
        .filter(col("slug").eq(lit(slug)))
        .collect()
        .unwrap();
    let grams = row
        .column("serving")
        .unwrap()
        .f32()
        .unwrap()
        .get(0)
        .unwrap();
    let source = row
        .column("serving_source")
        .unwrap()
        .str()
        .unwrap()
        .get(0)
        .unwrap()
        .to_owned();
    (grams, source)
}

#[test]
fn a_matching_crawl_serving_is_measured_in_grams_per_100_g() {
    let dir = tempfile::tempdir().unwrap();
    let recipes = Tables::build(&settings(&dir, CRAWL_RATINGS))
        .unwrap()
        .recipes;
    let (grams, source) = serving_of(&recipes, "1-2-3-cheddar-broccoli-casserole");
    assert_eq!(source, "measured");
    assert!((grams - 200.0).abs() < 1e-3, "serving {grams} g");
}

#[test]
fn a_disagreeing_macronutrient_makes_the_serving_similar() {
    let dir = tempfile::tempdir().unwrap();
    let recipes = Tables::build(&settings(&dir, CRAWL_RATINGS))
        .unwrap()
        .recipes;
    let (_, source) = serving_of(&recipes, "annettes-great-ham-glaze");
    assert_eq!(source, "similar");
}

/// Ratings by two people. Recipe 99 is unknown even to the crawl.
const CRAWL_RATINGS: &str = "user_id,recipe_id,rating,date\n\
    7,10,5,2017-04-22\n\
    8,13,2,2013-06-20\n\
    7,11,4,2017-04-22\n\
    7,99,4,2017-04-22\n";

fn settings(dir: &tempfile::TempDir, ratings: &str) -> Settings {
    let written = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let mut settings = Settings::load(Path::new("settings.toml")).unwrap();
    settings.recipes.path = "tests/fixtures/recipes.csv".into();
    settings.crawl.recipes = written("recipes.csv", CRAWL_RECIPES);
    settings.crawl.ratings = written("ratings.csv", ratings);
    settings.matching.table = written("matches.csv", MATCHES);
    settings.prepared.recipes = dir.path().join("recipes.parquet");
    settings.prepared.ratings = dir.path().join("ratings.parquet");
    settings
}

fn names(frame: &DataFrame, condition: Expr) -> Vec<String> {
    let found = frame.clone().lazy().filter(condition).collect().unwrap();
    found
        .column("name")
        .unwrap()
        .str()
        .unwrap()
        .iter()
        .map(|name| name.unwrap().to_owned())
        .collect()
}

#[test]
fn recipes_keep_their_gaps_and_apostrophes() {
    let dir = tempfile::tempdir().unwrap();
    let recipes = Tables::build(&settings(&dir, CRAWL_RATINGS))
        .unwrap()
        .recipes;
    let cake = names(
        &recipes,
        col("slug")
            .eq(lit("1-2-3-cherry-poke-cake"))
            .and(col("minutes").is_null()),
    );
    assert_eq!(cake, ["1-2-3 Cherry Poke Cake"]);
    let sugared = col("ingredients")
        .list()
        .contains(lit("confectioners' sugar"), false);
    assert!(!names(&recipes, sugared).is_empty());
}

#[test]
fn a_rating_of_a_recipe_without_a_match_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let tables = Tables::build(&settings(&dir, CRAWL_RATINGS)).unwrap();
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
    ]
    .unwrap();
    assert!(joined.equals(&expected), "{joined}");
}

#[test]
fn saved_tables_come_back_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let settings = settings(&dir, CRAWL_RATINGS);
    let mut built = Tables::build(&settings).unwrap();
    built.save(&settings).unwrap();
    let loaded = Tables::load(&settings).unwrap();
    assert!(loaded.recipes.equals_missing(&built.recipes));
    assert!(loaded.ratings.equals_missing(&built.ratings));
}

#[test]
fn impossible_stars_stop_the_build() {
    let dir = tempfile::tempdir().unwrap();
    let bad = "user_id,recipe_id,rating,date\n7,10,9,2017-04-22\n";
    assert!(matches!(
        Tables::build(&settings(&dir, bad)),
        Err(DataError::Invalid { rows: 1, .. })
    ));
}

#[test]
fn a_shortened_ingredient_list_stops_the_build() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = settings(&dir, CRAWL_RATINGS);
    let text = std::fs::read_to_string(&settings.recipes.path).unwrap();
    settings.recipes.path = dir.path().join("short.csv");
    std::fs::write(
        &settings.recipes.path,
        text.replacen("'fig spread', ", "", 1),
    )
    .unwrap();
    assert!(matches!(
        Tables::build(&settings),
        Err(DataError::Invalid { rows: 1, .. })
    ));
}

#[test]
fn a_misspelt_setting_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let text = std::fs::read_to_string("settings.toml").unwrap();
    std::fs::write(&path, text.replacen("list_item", "list_itme", 1)).unwrap();
    assert!(Settings::load(&path).is_err());
}
