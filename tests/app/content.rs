use approx::assert_abs_diff_eq;
use assistant::content::{Content, ContentConfig};
use food_counsellor::models::content::build;
use ndarray::arr2;
use polars::prelude::{NamedFrom, Series, df};
use proptest::prelude::*;
use rstest::{fixture, rstest};

use crate::verdicts;

/// The similarity of dishes with these ingredients.
fn content(dishes: &[&[&str]]) -> Content {
    let lists = dishes.iter().map(|names| Series::new("".into(), *names));
    let recipes = df![
        "recipe" => (0..dishes.len() as u32).collect::<Vec<_>>(),
        "ingredients" => lists.collect::<Vec<_>>(),
    ];
    build(&recipes.unwrap()).unwrap()
}

/// The scores of all dishes for somebody who rated some.
fn scores(content: &Content, ratings: &[(u32, u8)]) -> Vec<f32> {
    let config = ContentConfig { neutral: 3.0 };
    content.scores(&verdicts(ratings), &config).unwrap()
}

#[fixture]
fn three_dishes() -> Content {
    content(&[
        &["flour", "sugar"],
        &["egg", "flour"],
        &["egg", "milk", "sugar"],
    ])
}

#[rstest]
fn tf_idf_rows_match_hand_computation(three_dishes: Content) {
    // Document frequencies: egg 2, flour 2, milk 1, sugar 2 over three dishes.
    let common = (4.0f32 / 3.0).ln() + 1.0;
    let rare = 2.0f32.ln() + 1.0;
    let norm = (2.0 * common * common + rare * rare).sqrt();
    let s = 1.0 / 2.0f32.sqrt();
    let rows = arr2(&[
        [0.0, s, 0.0, s],
        [s, s, 0.0, 0.0],
        [common / norm, 0.0, rare / norm, common / norm],
    ]);
    let got = [0, 1, 2].map(|dish| three_dishes.similar(dish).unwrap().to_vec());
    let want = rows.dot(&rows.t());
    assert_abs_diff_eq!(
        got.concat()[..],
        want.flatten().to_vec()[..],
        epsilon = 1e-5
    );
}

#[rstest]
fn similarity_pairs_match_similar(three_dishes: Content) {
    let pairs = three_dishes.similarity(0, &[1, 2]).unwrap();
    let row = three_dishes.similar(0).unwrap();
    assert_abs_diff_eq!(pairs[0], row[1], epsilon = 1e-5);
    assert_abs_diff_eq!(pairs[1], row[2], epsilon = 1e-5);
}

#[test]
fn shared_rare_ingredients_outrank_shared_common_ones() {
    // "a" and "b" appear in two dishes; "salt" and "pepper" in three.
    let content = content(&[
        &["a", "b", "salt", "pepper"],
        &["a", "b", "x1"],
        &["salt", "pepper", "y1"],
        &["salt", "z"],
        &["pepper", "w"],
    ]);
    let scores = scores(&content, &[(0, 5)]);
    assert!(scores[1] > scores[2], "{scores:?}");
}

#[test]
fn one_low_rating_pushes_its_neighbours_below_zero() {
    let content = content(&[&["salt", "pepper"], &["salt", "z"], &["z", "q"]]);
    // A 1-star verdict weighs -2, so the dish sharing "z" with it scores negative.
    let scores = scores(&content, &[(1, 1)]);
    assert!(scores[1] < 0.0 && scores[2] < 0.0, "{scores:?}");
}

#[rstest]
fn neutral_verdicts_give_zero_scores(three_dishes: Content) {
    assert_eq!(scores(&three_dishes, &[(0, 3), (1, 3)]), [0.0; 3]);
}

#[rstest]
fn single_liked_verdict_scores_like_similar(three_dishes: Content) {
    let (got, want) = (scores(&three_dishes, &[(0, 4)]), three_dishes.similar(0));
    assert_abs_diff_eq!(got[..], want.unwrap().to_vec()[..], epsilon = 1e-5);
}

#[rstest]
fn out_of_range_dish_is_an_error(three_dishes: Content) {
    let config = ContentConfig { neutral: 3.0 };
    assert!(three_dishes.scores(&verdicts(&[(9, 3)]), &config).is_err());
    assert!(three_dishes.similar(3).is_err());
    assert!(three_dishes.similarity(0, &[7]).is_err());
    assert!(three_dishes.similarity(7, &[0]).is_err());
}

proptest! {
    #[test]
    fn scores_are_finite_for_any_verdicts(
        ratings in proptest::collection::vec((0u32..3, 1u8..=5), 0..12),
    ) {
        let scores = scores(&three_dishes(), &ratings);
        prop_assert!(scores.iter().all(|value| value.is_finite()));
    }
}
