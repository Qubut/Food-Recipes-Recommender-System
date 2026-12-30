//! Fixture settings and a trained assistant built from the course fixture, shared by the
//! integration tests and the sample, so that none of them has to read the prepared artifacts.

use std::path::Path;

use assistant::Assistant;
use food_counsellor::data::Tables;
use food_counsellor::models::taste::Taste;
use food_counsellor::pack;
use food_counsellor::settings::Settings;
use polars::prelude::{DataType, LazyCsvReader, LazyFileListReader, PlRefPath, col, lit};

/// Settings that read the course fixture, with a crawl derived from it: every fixture dish
/// gets a number and a serving of 100 g whose nutrition equals the course's values per 100 g,
/// and users rate overlapping slices of the fixture.
pub fn fixture_settings(dir: &tempfile::TempDir) -> Settings {
    let fixture = LazyCsvReader::new(PlRefPath::new("tests/fixtures/recipes.csv"))
        .with_infer_schema_length(None)
        .finish()
        .unwrap()
        .select([
            col("recipe_id")
                .str()
                .extract(lit(r"/recipe/([^/]+)/"), 1)
                .alias("slug"),
            col("recipe_name"),
            col("kcal").cast(DataType::Float64),
            col("protein").cast(DataType::Float64),
            col("carbohydrates").cast(DataType::Float64),
            col("fat").cast(DataType::Float64),
        ])
        .collect()
        .unwrap();
    let floats = |name: &str| -> Vec<f64> {
        fixture
            .column(name)
            .unwrap()
            .f64()
            .unwrap()
            .iter()
            .map(|value| value.unwrap())
            .collect()
    };
    let texts = |name: &str| -> Vec<String> {
        let column = fixture.column(name).unwrap().str().unwrap();
        column.iter().map(|text| text.unwrap().to_owned()).collect()
    };
    let (slugs, names) = (texts("slug"), texts("recipe_name"));
    let (kcal, protein, carbohydrates, fat) = (
        floats("kcal"),
        floats("protein"),
        floats("carbohydrates"),
        floats("fat"),
    );
    // The portal's numbers are not in the fixture, so each dish gets its row number as one.
    let ids: Vec<i64> = (1..=names.len() as i64).collect();
    let mut recipes = String::from("recipe_id,recipe_name,kcal,protein,carbohydrates,fat\n");
    for (row, (id, name)) in ids.iter().zip(&names).enumerate() {
        recipes.push_str(&format!(
            "{id},\"{name}\",{},{},{},{}\n",
            kcal[row], protein[row], carbohydrates[row], fat[row]
        ));
    }
    let mut matches = String::from("recipe_id,slug\n");
    for (id, slug) in ids.iter().zip(&slugs) {
        matches.push_str(&format!("{id},{slug}\n"));
    }
    let mut ratings = String::from("user_id,recipe_id,rating,date\n");
    for user in 1..=30_usize {
        for step in 0..8_usize {
            let dish = ids[(user * 13 + step * 7) % ids.len()];
            let stars = (user + step) % 5 + 1;
            ratings.push_str(&format!("{user},{dish},{stars},2017-04-22\n"));
        }
    }
    let written = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let mut settings = Settings::load(Path::new("settings.toml")).unwrap();
    settings.recipes.path = "tests/fixtures/recipes.csv".into();
    settings.crawl.recipes = written("recipes.csv", &recipes);
    settings.crawl.ratings = written("ratings.csv", &ratings);
    settings.matching.table = written("matches.csv", &matches);
    settings.prepared.recipes = dir.path().join("prepared-recipes.parquet");
    settings.prepared.ratings = dir.path().join("prepared-ratings.parquet");
    settings.knowledge.aliases = dir.path().join("no-aliases.csv");
    settings
}

/// Prepared tables of `settings` and a taste model trained on their ratings.
pub fn trained(settings: &Settings, dir: &tempfile::TempDir) -> (Tables, Taste) {
    let tables = Tables::build(settings).unwrap();
    let runs = dir.path().join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    let taste = settings
        .methods
        .taste
        .train(
            &tables.ratings,
            &tables.ratings,
            tables.recipes.height(),
            &settings.methods.popular,
            &runs,
            settings.methods.taste.patience,
        )
        .unwrap();
    (tables, taste)
}

/// An assistant trained on the ratings of `settings` and read back from its packed file, as the
/// Worker reads it, with the tables and the model it was built from.
pub fn assistant_from(settings: &Settings, dir: &tempfile::TempDir) -> (Assistant, Tables, Taste) {
    let (tables, taste) = trained(settings, dir);
    let packed = dir.path().join("assistant.bin");
    pack::save(&pack::build(settings, &tables, &taste).unwrap(), &packed).unwrap();
    (pack::open(&packed).unwrap(), tables, taste)
}
