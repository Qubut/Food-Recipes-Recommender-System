//! Packs a small assistant from the 140 recipes of the tests, for a machine without the full data.
//!
//! The people and their ratings are made up, so what it learns about taste means nothing. Diets,
//! storage times, nutrition and the shopping list work as in the full one.

use food_counsellor::pack;

#[path = "../tests/support/mod.rs"]
mod support;

fn main() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let settings = support::fixture_settings(&dir);
    let (assistant, ..) = support::assistant_from(&settings, &dir);
    let folder = settings.packed.parent().expect("a folder");
    std::fs::create_dir_all(folder).expect("a writable folder");
    pack::save(&assistant, &settings.packed).expect("a writable file");
}
