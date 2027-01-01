use approx::assert_abs_diff_eq;
use food_counsellor::models::baselines::PopularConfig;
use food_counsellor::models::taste::TasteConfig;
use itertools::iproduct;
use polars::prelude::DataFrame;

use crate::{ratings, verdicts};

const RECIPES: usize = 20;
/// Every like counts the same, however old it is.
const EVEN: PopularConfig = PopularConfig {
    half_life_days: f64::INFINITY,
};

fn config() -> TasteConfig {
    TasteConfig {
        factors: 16.try_into().unwrap(),
        init_std: 0.1,
        history: 4.try_into().unwrap(),
        epochs: 20,
        patience: 20,
        k: 3.try_into().unwrap(),
        batch: 64.try_into().unwrap(),
        learning_rate: 0.02,
        weight_decay: 1e-4,
        seed: 7,
    }
}

/// Even people like only even dishes and odd people only odd ones.
fn two_camps(people: std::ops::Range<u64>) -> DataFrame {
    ratings(iproduct!(people, 0..8).map(|(person, step)| {
        let dish = person % 2 + 2 * ((person / 2 * 3 + step * 7) % 10);
        (person, dish as u32, 5, step as i32)
    }))
}

fn mean(scores: &[f32], parity: usize) -> f32 {
    scores.iter().skip(parity).step_by(2).sum::<f32>() / 10.0
}

#[test]
fn learns_camps_ignores_padding_and_survives_saving() {
    let directory = tempfile::tempdir().unwrap();
    let (past, future) = (two_camps(0..200), two_camps(200..240));
    let taste = config().train(&past, &future, RECIPES, &EVEN, directory.path(), 20);
    let taste = taste.unwrap();

    let scores = taste.scores(&[vec![2, 4], vec![3, 5]]).unwrap();
    assert!(mean(&scores[0], 0) > mean(&scores[0], 1));
    assert!(mean(&scores[1], 1) > mean(&scores[1], 0));

    let alone = taste.scores(&[vec![2]]).unwrap();
    let padded = taste.scores(&[vec![2], vec![3, 5, 7, 9]]).unwrap();
    assert_abs_diff_eq!(alone[0][..], padded[0][..], epsilon = 1e-5);

    let path = directory.path().join("model.bpk");
    taste.save(&path).unwrap();
    let loaded = config().load(RECIPES, &path).unwrap();
    let again = loaded.scores(&[vec![2]]).unwrap();
    assert_abs_diff_eq!(alone[0][..], again[0][..], epsilon = 1e-5);

    // The numbers handed to the assistant score a dish as the model does. Dish 5 is left out of
    // them, so a history of dishes 2, 5 and 4 counts as dishes 2 and 4. The factors keep 16 bits,
    // so the scores agree to about one part in ten thousand of the largest.
    let kept = (0..RECIPES as u32)
        .filter(|&dish| dish != 5)
        .collect::<Vec<_>>();
    let learned = taste.learned(kept.clone(), 2).unwrap();
    let liked = verdicts(&[(2, 5), (5, 5), (4, 5), (6, 5)]);
    let same = learned.scores(&learned.history(&liked));
    let largest = same
        .iter()
        .fold(0.0_f32, |most, score| most.max(score.abs()));
    let whole = kept.iter().map(|&dish| scores[0][dish as usize]);
    let whole = whole.collect::<Vec<_>>();
    assert_abs_diff_eq!(whole[..], same[..], epsilon = 1e-4 * largest);
}
