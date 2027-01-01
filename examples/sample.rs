//! Packs a small assistant from the 140 recipes of the tests, for a machine without the full data.
//!
//! The people and their ratings are made up, so what it learns about taste means nothing. Diets,
//! storage times, nutrition and the shopping list work as in the full one.

use food_counsellor::pack;

#[path = "../tests/app/fixture.rs"]
mod fixture;

fn main() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let settings = fixture::settings(&dir);
    let (assistant, _) = fixture::assistant(&settings, &dir);
    let folder = settings.packed.parent().expect("a folder");
    std::fs::create_dir_all(folder).expect("a writable folder");
    pack::save(&assistant, &settings.packed).expect("a writable file");
}
