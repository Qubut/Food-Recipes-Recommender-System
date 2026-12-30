use std::path::Path;

use approx::assert_abs_diff_eq;
use assistant::domain::{Stars, Verdict};
use food_counsellor::eval::evaluation::{EvaluationConfig, Split};
use food_counsellor::models::baselines::PopularConfig;
use food_counsellor::models::taste::{Taste, TasteConfig};
use polars::prelude::*;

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
    let rows: Vec<(u64, u32, i32)> = people
        .flat_map(|person| {
            (0..8).map(move |step| {
                let dish = (person % 2 + 2 * ((person / 2 * 3 + step * 7) % 10)) as u32;
                (person, dish, step as i32)
            })
        })
        .collect();
    df![
        "user" => rows.iter().map(|r| r.0).collect::<Vec<_>>(),
        "recipe" => rows.iter().map(|r| r.1).collect::<Vec<_>>(),
        "stars" => vec![5_u8; rows.len()],
        "date" => rows.iter().map(|r| r.2).collect::<Vec<_>>(),
    ]
    .unwrap()
    .lazy()
    .with_column(col("date").cast(DataType::Date))
    .collect()
    .unwrap()
}

fn trained(directory: &Path) -> Taste {
    config()
        .train(
            &two_camps(0..200),
            &two_camps(200..240),
            RECIPES,
            &EVEN,
            directory,
            20,
        )
        .unwrap()
}

fn mean(scores: &[f32], parity: usize) -> f32 {
    scores.iter().skip(parity).step_by(2).sum::<f32>() / 10.0
}

#[test]
fn learns_camps_ignores_padding_and_survives_saving() {
    let directory = tempfile::tempdir().unwrap();
    let taste = trained(directory.path());

    let scores = taste.scores(&[vec![2, 4], vec![3, 5]]).unwrap();
    assert!(mean(&scores[0], 0) > mean(&scores[0], 1));
    assert!(mean(&scores[1], 1) > mean(&scores[1], 0));

    let alone = taste.scores(&[vec![2]]).unwrap();
    let padded = taste.scores(&[vec![2], vec![3, 5, 7, 9]]).unwrap();
    for (a, b) in alone[0].iter().zip(&padded[0]) {
        assert_abs_diff_eq!(*a, *b, epsilon = 1e-5);
    }

    let path = directory.path().join("model.bpk");
    taste.save(&path).unwrap();
    let loaded = config().load(RECIPES, &path).unwrap();
    let again = loaded.scores(&[vec![2]]).unwrap();
    for (a, b) in alone[0].iter().zip(&again[0]) {
        assert_abs_diff_eq!(*a, *b, epsilon = 1e-5);
    }

    // The numbers handed to the assistant score a dish as the model does. Dish 5 is left out of
    // them, so a history of dishes 2, 5 and 4 counts as dishes 2 and 4. The factors keep 16 bits,
    // so the scores agree to about one part in ten thousand of the largest.
    let kept = (0..RECIPES as u32)
        .filter(|&dish| dish != 5)
        .collect::<Vec<_>>();
    let learned = taste.learned(kept.clone(), 2).unwrap();
    let liked = [2, 5, 4, 6].map(|recipe| Verdict {
        recipe,
        stars: Stars::try_new(5).unwrap(),
    });
    let same = learned.scores(&learned.history(&liked));
    assert_eq!(same.len(), kept.len());
    let largest = same
        .iter()
        .fold(0.0_f32, |most, score| most.max(score.abs()));
    for (dish, score) in kept.iter().zip(same) {
        assert_abs_diff_eq!(scores[0][*dish as usize], score, epsilon = 1e-4 * largest);
    }
}

#[test]
#[ignore = "trains on artifacts/ratings.parquet; run with --release"]
fn one_epoch_on_all_ratings() {
    let ratings = LazyFrame::scan_parquet(
        PlRefPath::new("artifacts/ratings.parquet"),
        Default::default(),
    )
    .unwrap()
    .collect()
    .unwrap();
    let split = Split::by_time(
        &ratings,
        &EvaluationConfig {
            train_share: 0.8,
            known_share: 0.9,
            k: 3,
            active_from: 5,
        },
    )
    .unwrap();
    let config = TasteConfig {
        factors: 64.try_into().unwrap(),
        history: 20.try_into().unwrap(),
        epochs: 1,
        batch: 1024.try_into().unwrap(),
        learning_rate: 0.002,
        ..config()
    };
    let directory = tempfile::tempdir().unwrap();
    let started = std::time::Instant::now();
    let taste = config
        .train(
            &split.train,
            &split.validation,
            58_424,
            &EVEN,
            directory.path(),
            1,
        )
        .unwrap();
    println!("one epoch with validation: {:?}", started.elapsed());
    let started = std::time::Instant::now();
    let explained = taste
        .scores(
            &(0..20)
                .map(|left_out| vec![left_out, 30, 40])
                .collect::<Vec<_>>(),
        )
        .unwrap();
    println!("20 histories scored: {:?}", started.elapsed());
    assert!(explained.iter().flatten().all(|score| score.is_finite()));
}
