use std::num::NonZeroUsize;
use std::path::Path;
use std::time::Instant;

use approx::assert_abs_diff_eq;
use food_counsellor::data::Tables;
use food_counsellor::models::baselines::{ItemKnn, ItemKnnConfig, Popular, PopularConfig};
use food_counsellor::settings::Settings;
use polars::prelude::{Column, DataFrame};

/// Ratings as `(user, recipe, stars, day)` rows.
fn dated(rows: &[(u64, u32, u8, i32)]) -> DataFrame {
    DataFrame::new_infer_height(vec![
        Column::new(
            "user".into(),
            rows.iter().map(|row| row.0).collect::<Vec<u64>>(),
        ),
        Column::new(
            "recipe".into(),
            rows.iter().map(|row| row.1).collect::<Vec<u32>>(),
        ),
        Column::new(
            "stars".into(),
            rows.iter().map(|row| row.2).collect::<Vec<u8>>(),
        ),
        Column::new(
            "date".into(),
            rows.iter().map(|row| row.3).collect::<Vec<i32>>(),
        ),
    ])
    .unwrap()
}

/// Ratings as `(user, recipe, stars)` rows, all on the same day.
fn ratings(rows: &[(u64, u32, u8)]) -> DataFrame {
    let dated_rows: Vec<(u64, u32, u8, i32)> = rows
        .iter()
        .map(|&(user, recipe, stars)| (user, recipe, stars, 0))
        .collect();
    dated(&dated_rows)
}

#[test]
fn popularity_counts_only_liked_ratings() {
    let table = ratings(&[(1, 0, 5), (2, 0, 4), (3, 0, 3), (1, 1, 2), (2, 2, 5)]);
    let popular = Popular::fit(
        &table,
        3,
        &PopularConfig {
            half_life_days: f64::INFINITY,
        },
    )
    .unwrap();
    assert_eq!(popular.scores().to_vec(), vec![2.0, 0.0, 1.0]);
}

#[test]
fn novelty_is_finite_and_largest_for_the_rarest_dish() {
    // Dish 0 has three liked ratings, dish 1 one, dish 2 none.
    let table = ratings(&[(1, 0, 5), (2, 0, 5), (3, 0, 5), (4, 1, 5)]);
    let popular = Popular::fit(
        &table,
        3,
        &PopularConfig {
            half_life_days: f64::INFINITY,
        },
    )
    .unwrap();
    let novelty = popular.novelty();
    assert!(novelty.iter().all(|value| value.is_finite()));
    assert!(novelty[0] < novelty[1]);
    assert_abs_diff_eq!(novelty[2], novelty[1], epsilon = 1e-6);
}

/// Users 0 to 3 over items 0 to 2: item 0 is liked by users 0, 1 and 3; item 1 by 0, 2 and 3;
/// item 2 by 2 and 3. Cosines: (0, 1) = 2/3, (0, 2) = 1/sqrt(6), (1, 2) = 2/sqrt(6).
fn four_by_three() -> DataFrame {
    ratings(&[
        (0, 0, 5),
        (0, 1, 5),
        (1, 0, 5),
        (2, 1, 5),
        (2, 2, 5),
        (3, 0, 5),
        (3, 1, 5),
        (3, 2, 5),
    ])
}

fn knn_config(neighbours: usize) -> ItemKnnConfig {
    ItemKnnConfig {
        neighbours,
        block_rows: NonZeroUsize::new(2).unwrap(),
        shrinkage: 0.0,
    }
}

#[test]
fn shrinkage_scales_each_cosine_by_shared_over_shared_plus_shrinkage() {
    // Shared users with shrinkage 1: (0, 1) has 2 shared users, cosine 2/3, so 2/3 * 2/3 = 4/9.
    // (0, 2) has 1 shared user, cosine 1/sqrt(6), so 1/2 * 1/sqrt(6). (2, 1) has 2 shared users,
    // cosine 2/sqrt(6), so 2/3 * 2/sqrt(6).
    let config = ItemKnnConfig {
        shrinkage: 1.0,
        ..knn_config(2)
    };
    let knn = ItemKnn::fit(&four_by_three(), 3, &config).unwrap();
    let from_zero = knn.scores(&[0]).unwrap();
    assert_abs_diff_eq!(from_zero[1], 4.0 / 9.0, epsilon = 1e-5);
    assert_abs_diff_eq!(from_zero[2], 0.5 / 6.0f32.sqrt(), epsilon = 1e-5);
    let from_two = knn.scores(&[2]).unwrap();
    assert_abs_diff_eq!(from_two[0], 0.5 / 6.0f32.sqrt(), epsilon = 1e-5);
    assert_abs_diff_eq!(from_two[1], 4.0 / (3.0 * 6.0f32.sqrt()), epsilon = 1e-5);
}

#[test]
fn half_life_halves_a_like_per_period_before_the_newest() {
    // Newest like is on day 10. With a half-life of 10 days, a like on day 0 weighs 0.5.
    // Dish 0: 0.5 + 1.0 = 1.5. Dish 1: 1.0. Dish 2 has no like.
    let table = dated(&[(1, 0, 5, 0), (2, 0, 5, 10), (3, 1, 5, 10), (4, 2, 3, 10)]);
    let popular = Popular::fit(
        &table,
        3,
        &PopularConfig {
            half_life_days: 10.0,
        },
    )
    .unwrap();
    assert_abs_diff_eq!(popular.scores()[0], 1.5, epsilon = 1e-6);
    assert_abs_diff_eq!(popular.scores()[1], 1.0, epsilon = 1e-6);
    assert_abs_diff_eq!(popular.scores()[2], 0.0, epsilon = 1e-6);
}

#[test]
fn item_knn_matches_hand_computed_cosines() {
    let knn = ItemKnn::fit(&four_by_three(), 3, &knn_config(2)).unwrap();
    let from_zero = knn.scores(&[0]).unwrap();
    assert_abs_diff_eq!(from_zero[0], 0.0, epsilon = 1e-5);
    assert_abs_diff_eq!(from_zero[1], 2.0 / 3.0, epsilon = 1e-5);
    assert_abs_diff_eq!(from_zero[2], 1.0 / 6.0f32.sqrt(), epsilon = 1e-5);
    let from_two = knn.scores(&[2]).unwrap();
    assert_abs_diff_eq!(from_two[0], 1.0 / 6.0f32.sqrt(), epsilon = 1e-5);
    assert_abs_diff_eq!(from_two[1], 2.0 / 6.0f32.sqrt(), epsilon = 1e-5);
}

#[test]
fn one_neighbour_keeps_exactly_the_best_one() {
    let knn = ItemKnn::fit(&four_by_three(), 3, &knn_config(1)).unwrap();
    let from_zero = knn.scores(&[0]).unwrap();
    assert_eq!(from_zero.iter().filter(|value| **value != 0.0).count(), 1);
    assert_abs_diff_eq!(from_zero[1], 2.0 / 3.0, epsilon = 1e-5);
    let from_two = knn.scores(&[2]).unwrap();
    assert_eq!(from_two.iter().filter(|value| **value != 0.0).count(), 1);
    assert_abs_diff_eq!(from_two[1], 2.0 / 6.0f32.sqrt(), epsilon = 1e-5);
}

#[test]
fn item_knn_rejects_an_unknown_liked_dish() {
    let knn = ItemKnn::fit(&four_by_three(), 3, &knn_config(2)).unwrap();
    assert!(knn.scores(&[7]).is_err());
}

#[test]
#[ignore = "needs artifacts/ratings.parquet; run with --release"]
fn item_knn_on_all_ratings() {
    let settings = Settings::load(Path::new("settings.toml")).unwrap();
    let tables = Tables::load(&settings).unwrap();
    let config: ItemKnnConfig =
        toml::from_str("neighbours = 50\nblock_rows = 4096\nshrinkage = 10.0").unwrap();
    let started = Instant::now();
    let knn = ItemKnn::fit(&tables.ratings, tables.recipes.height(), &config).unwrap();
    eprintln!(
        "ItemKnn::fit over {} ratings: {:?}",
        tables.ratings.height(),
        started.elapsed()
    );
    let scores = knn.scores(&[0, 1, 2]).unwrap();
    eprintln!(
        "scores finite: {}",
        scores.iter().all(|value| value.is_finite())
    );
    eprintln!("VmHWM: {}", peak_memory_line());
}

fn peak_memory_line() -> String {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|line| line.starts_with("VmHWM:"))
        .unwrap_or("VmHWM unavailable")
        .to_owned()
}
