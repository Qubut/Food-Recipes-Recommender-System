use approx::assert_abs_diff_eq;
use food_counsellor::models::baselines::{ItemKnn, ItemKnnConfig, Popular, PopularConfig};
use rstest::rstest;

use crate::ratings;

/// The popularity of dishes 0 to 2.
fn popular<const N: usize>(rows: [(u64, u32, u8, i32); N], half_life_days: f64) -> Popular {
    Popular::fit(&ratings(rows), 3, &PopularConfig { half_life_days }).unwrap()
}

/// Dishes 0 to 2, liked by the people (0, 1, 3), (0, 2, 3) and (2, 3).
fn knn(neighbours: usize, shrinkage: f32) -> ItemKnn {
    let likes = [
        (0, 0),
        (0, 1),
        (1, 0),
        (2, 1),
        (2, 2),
        (3, 0),
        (3, 1),
        (3, 2),
    ];
    let likes = likes.map(|(person, dish)| (person, dish, 5, 0));
    let config = ItemKnnConfig {
        neighbours,
        block_rows: 2.try_into().unwrap(),
        shrinkage,
    };
    ItemKnn::fit(&ratings(likes), 3, &config).unwrap()
}

#[test]
fn popularity_counts_only_liked_ratings() {
    let rows = [
        (1, 0, 5, 0),
        (2, 0, 4, 0),
        (3, 0, 3, 0),
        (1, 1, 2, 0),
        (2, 2, 5, 0),
    ];
    let popular = popular(rows, f64::INFINITY);
    assert_eq!(popular.scores().to_vec(), [2.0, 0.0, 1.0]);
}

/// The newest like is on day 10, so a like on day 0 weighs 0.5 with a half-life of 10 days.
#[test]
fn half_life_halves_a_like_per_period_before_the_newest() {
    let rows = [(1, 0, 5, 0), (2, 0, 5, 10), (3, 1, 5, 10), (4, 2, 3, 10)];
    let scores = popular(rows, 10.0).scores().to_vec();
    assert_abs_diff_eq!(scores[..], [1.5, 1.0, 0.0][..], epsilon = 1e-6);
}

#[test]
fn novelty_is_finite_and_largest_for_the_rarest_dish() {
    // Dish 0 has three liked ratings, dish 1 one, dish 2 none.
    let rows = [(1, 0, 5, 0), (2, 0, 5, 0), (3, 0, 5, 0), (4, 1, 5, 0)];
    let novelty = popular(rows, f64::INFINITY).novelty();
    assert!(novelty.iter().all(|value| value.is_finite()));
    assert!(novelty[0] < novelty[1]);
    assert_abs_diff_eq!(novelty[2], novelty[1], epsilon = 1e-6);
}

/// The cosines are 2/3 for dishes 0 and 1, 1/√6 for 0 and 2, and 2/√6 for 1 and 2. A shrinkage of 1
/// multiplies a pair by 2/3 when two people like both and by 1/2 when one does.
#[rstest]
#[case::cosine(2, 0.0, 0, [0.0, 2.0 / 3.0, 1.0 / 6.0_f32.sqrt()])]
#[case::cosine(2, 0.0, 2, [1.0 / 6.0_f32.sqrt(), 2.0 / 6.0_f32.sqrt(), 0.0])]
#[case::one_neighbour(1, 0.0, 0, [0.0, 2.0 / 3.0, 0.0])]
#[case::one_neighbour(1, 0.0, 2, [0.0, 2.0 / 6.0_f32.sqrt(), 0.0])]
#[case::shrunk(2, 1.0, 0, [0.0, 4.0 / 9.0, 0.5 / 6.0_f32.sqrt()])]
#[case::shrunk(2, 1.0, 2, [0.5 / 6.0_f32.sqrt(), 4.0 / (3.0 * 6.0_f32.sqrt()), 0.0])]
fn item_knn_matches_hand_computed_similarities(
    #[case] neighbours: usize,
    #[case] shrinkage: f32,
    #[case] liked: u32,
    #[case] want: [f32; 3],
) {
    let scores = knn(neighbours, shrinkage).scores(&[liked]).unwrap();
    assert_abs_diff_eq!(scores.to_vec()[..], want[..], epsilon = 1e-5);
}

#[test]
fn item_knn_rejects_an_unknown_liked_dish() {
    assert!(knn(2, 0.0).scores(&[7]).is_err());
}
