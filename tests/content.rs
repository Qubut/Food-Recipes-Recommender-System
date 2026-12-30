use std::path::Path;
use std::time::Instant;

use approx::assert_abs_diff_eq;
use assistant::content::{Content, ContentConfig};
use assistant::domain::{Stars, Verdict};
use food_counsellor::data::Tables;
use food_counsellor::models::content::build;
use food_counsellor::settings::Settings;
use ndarray::arr2;
use polars::prelude::{DataFrame, NamedFrom, Series};
use proptest::prelude::*;

/// Builds the recipe table: row `i` is dish `i`, with its ingredient list.
fn recipes(dishes: &[&[&str]]) -> DataFrame {
    let lists: Vec<Series> = dishes
        .iter()
        .map(|items| Series::new("".into(), *items))
        .collect();
    let recipe = Series::new(
        "recipe".into(),
        (0..dishes.len() as u32).collect::<Vec<u32>>(),
    );
    let ingredients = Series::new("ingredients".into(), lists);
    DataFrame::new_infer_height(vec![recipe.into(), ingredients.into()]).unwrap()
}

fn verdict(recipe: u32, stars: u8) -> Verdict {
    Verdict {
        recipe,
        stars: Stars::try_new(stars).unwrap(),
    }
}

fn config() -> ContentConfig {
    ContentConfig { neutral: 3.0 }
}

/// Three dishes: flour and sugar; egg and flour; egg, milk and sugar.
fn three_dishes() -> Content {
    build(&recipes(&[
        &["flour", "sugar"],
        &["egg", "flour"],
        &["egg", "milk", "sugar"],
    ]))
    .unwrap()
}

#[test]
fn tf_idf_rows_match_hand_computation() {
    // Document frequencies: egg 2, flour 2, milk 1, sugar 2 over three dishes.
    let common = (4.0f32 / 3.0).ln() + 1.0;
    let rare = 2.0f32.ln() + 1.0;
    let norm = (2.0 * common * common + rare * rare).sqrt();
    let s = 1.0 / 2.0f32.sqrt();
    let expected = arr2(&[
        [0.0, s, 0.0, s],
        [s, s, 0.0, 0.0],
        [common / norm, 0.0, rare / norm, common / norm],
    ]);
    let content = three_dishes();
    for dish in 0..3 {
        let row = content.similar(dish).unwrap();
        for (got, other) in row.iter().zip(expected.rows()) {
            let want = expected.row(dish as usize).dot(&other);
            assert_abs_diff_eq!(*got, want, epsilon = 1e-5);
        }
    }
}

#[test]
fn similar_has_unit_self_similarity() {
    let content = three_dishes();
    for dish in 0..3 {
        let similar = content.similar(dish).unwrap();
        assert_abs_diff_eq!(similar[dish as usize], 1.0, epsilon = 1e-5);
    }
}

#[test]
fn similarity_pairs_match_similar() {
    let content = three_dishes();
    let pairs = content.similarity(0, &[1, 2]).unwrap();
    let row = content.similar(0).unwrap();
    assert_abs_diff_eq!(pairs[0], row[1], epsilon = 1e-5);
    assert_abs_diff_eq!(pairs[1], row[2], epsilon = 1e-5);
    assert!(content.similarity(0, &[7]).is_err());
    assert!(content.similarity(7, &[0]).is_err());
}

#[test]
fn shared_rare_ingredients_outrank_shared_common_ones() {
    // "a" and "b" appear in two dishes; "salt" and "pepper" in three.
    let content = build(&recipes(&[
        &["a", "b", "salt", "pepper"],
        &["a", "b", "x1"],
        &["salt", "pepper", "y1"],
        &["salt", "z"],
        &["pepper", "w"],
    ]))
    .unwrap();
    let scores = content.scores(&[verdict(0, 5)], &config()).unwrap();
    assert!(scores[1] > scores[2], "{scores:?}");
}

#[test]
fn one_low_rating_pushes_its_neighbours_below_zero() {
    let content = build(&recipes(&[
        &["salt", "pepper"],
        &["salt", "z"],
        &["z", "q"],
    ]))
    .unwrap();
    // A 1-star verdict weighs -2, so the dish sharing "z" with it scores negative.
    let scores = content.scores(&[verdict(1, 1)], &config()).unwrap();
    assert!(scores[2] < 0.0, "{scores:?}");
    assert!(scores[1] < 0.0, "{scores:?}");
}

#[test]
fn neutral_verdicts_give_zero_scores() {
    let content = three_dishes();
    let scores = content
        .scores(&[verdict(0, 3), verdict(1, 3)], &config())
        .unwrap();
    assert_eq!(scores, [0.0; 3]);
}

#[test]
fn single_liked_verdict_scores_like_similar() {
    let content = three_dishes();
    let scores = content.scores(&[verdict(0, 4)], &config()).unwrap();
    for (got, want) in scores.iter().zip(content.similar(0).unwrap().iter()) {
        assert_abs_diff_eq!(got, want, epsilon = 1e-5);
    }
}

#[test]
fn out_of_range_dish_is_an_error() {
    let content = three_dishes();
    assert!(content.scores(&[verdict(9, 3)], &config()).is_err());
    assert!(content.similar(3).is_err());
}

#[test]
#[ignore = "needs artifacts/recipes.parquet and artifacts/ratings.parquet; run with --release"]
fn timings_on_prepared_tables() {
    let settings = Settings::load(Path::new("settings.toml")).unwrap();
    let tables = Tables::load(&settings).unwrap();

    let started = Instant::now();
    let content = build(&tables.recipes).unwrap();
    eprintln!("build: {:?}", started.elapsed());

    let verdicts = [verdict(0, 5), verdict(1, 2), verdict(2, 4)];
    let started = Instant::now();
    let scores = content.scores(&verdicts, &config()).unwrap();
    eprintln!(
        "scores: {:?} for {} dishes",
        started.elapsed(),
        scores.len()
    );
}

proptest! {
    #[test]
    fn scores_are_finite_for_any_verdicts(
        verdicts in proptest::collection::vec((0u32..3, 1u8..=5), 0..12),
    ) {
        let content = three_dishes();
        let verdicts: Vec<Verdict> = verdicts
            .into_iter()
            .map(|(recipe, stars)| verdict(recipe, stars))
            .collect();
        let scores = content.scores(&verdicts, &config()).unwrap();
        prop_assert!(scores.iter().all(|value| value.is_finite()));
    }
}
