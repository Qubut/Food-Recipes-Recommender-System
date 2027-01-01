//! Settings and a trained assistant over a few real recipes and invented people, so that neither the
//! tests nor the sample need the full data.

use std::fs::File;
use std::path::Path;

use assistant::Assistant;
use food_counsellor::data::{NUTRITION, Tables};
use food_counsellor::pack;
use food_counsellor::settings::Settings;
use itertools::{Itertools, iproduct};
use polars::prelude::{
    CsvWriter, DataFrame, DataType, LazyCsvReader, LazyFileListReader, PlRefPath, SerWriter, col,
    cols, df, lit,
};
use tempfile::TempDir;

/// Settings that read the recipes of the tests and a crawl made from them: every dish gets a number
/// and a serving of 100 g, and 30 people rate overlapping slices of the dishes.
pub fn settings(dir: &TempDir) -> Settings {
    let mut settings = Settings::load(Path::new("settings.toml")).unwrap();
    settings.recipes.path = "tests/fixtures/recipes.csv".into();
    let slug = col("recipe_id").str().extract(lit(r"/recipe/([^/]+)/"), 1);
    let dishes = LazyCsvReader::new(PlRefPath::new("tests/fixtures/recipes.csv"))
        .with_infer_schema_length(None)
        .finish()
        .unwrap()
        .select([
            slug.alias("slug"),
            col("recipe_name"),
            cols(NUTRITION).as_expr().cast(DataType::Float64),
        ])
        .with_row_index("recipe_id", Some(1))
        .collect()
        .unwrap();
    let count = dishes.height() as u32;
    let rated = iproduct!(1..=30, 0..8).map(|(user, step)| {
        let dish = (user * 13 + step * 7) % count + 1;
        (user, dish, (user + step) % 5 + 1, "2017-04-22")
    });
    let (user, dish, stars, date): (Vec<u32>, Vec<u32>, Vec<u32>, Vec<&str>) = rated.multiunzip();
    let ratings = df!["user_id" => user, "recipe_id" => dish, "rating" => stars, "date" => date];

    let written = |name: &str, mut table: DataFrame| {
        let path = dir.path().join(name);
        let file = File::create(&path).unwrap();
        CsvWriter::new(file).finish(&mut table).unwrap();
        path
    };
    settings.crawl.recipes = written("recipes.csv", dishes.drop("slug").unwrap());
    settings.crawl.ratings = written("ratings.csv", ratings.unwrap());
    let matches = dishes.select(["recipe_id", "slug"]).unwrap();
    settings.matching.table = written("matches.csv", matches);
    settings.prepared.recipes = dir.path().join("prepared-recipes.parquet");
    settings.prepared.ratings = dir.path().join("prepared-ratings.parquet");
    settings.knowledge.aliases = dir.path().join("no-aliases.csv");
    settings
}

/// An assistant trained on the ratings of `settings` and read back from its packed file, as the
/// Worker reads it, with the tables it was built from.
pub fn assistant(settings: &Settings, dir: &TempDir) -> (Assistant, Tables) {
    let tables = Tables::build(settings).unwrap();
    let runs = dir.path().join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    let config = &settings.methods.taste;
    let taste = config.train(
        &tables.ratings,
        &tables.ratings,
        tables.recipes.height(),
        &settings.methods.popular,
        &runs,
        config.patience,
    );
    let packed = dir.path().join("assistant.bin");
    let assistant = pack::build(settings, &tables, &taste.unwrap()).unwrap();
    pack::save(&assistant, &packed).unwrap();
    (pack::open(&packed).unwrap(), tables)
}
