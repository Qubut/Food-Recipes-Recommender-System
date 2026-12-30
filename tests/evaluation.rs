use approx::assert_abs_diff_eq;
use food_counsellor::eval::evaluation::{EvaluationConfig, per_person, relevant};
use polars::prelude::*;

fn config() -> EvaluationConfig {
    EvaluationConfig {
        train_share: 0.6,
        known_share: 0.8,
        k: 3,
        active_from: 2,
    }
}

fn ratings(rows: &[(u64, u32, u8, i32)]) -> DataFrame {
    df![
        "user" => rows.iter().map(|r| r.0).collect::<Vec<_>>(),
        "recipe" => rows.iter().map(|r| r.1).collect::<Vec<_>>(),
        "stars" => rows.iter().map(|r| r.2).collect::<Vec<_>>(),
        "date" => rows.iter().map(|r| r.3).collect::<Vec<_>>(),
    ]
    .unwrap()
    .lazy()
    .with_column(col("date").cast(DataType::Date))
    .collect()
    .unwrap()
}

fn column(frame: &DataFrame, name: &str) -> Vec<f64> {
    let values = frame.column(name).unwrap().f64().unwrap();
    values.iter().map(|value| value.unwrap()).collect()
}

/// Expected values come from running the course's own NDCG and Recall on these lists.
#[test]
fn scores_agree_with_the_course_metric() {
    let lists = df![
        "user" => [1_u64, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4, 4],
        "place" => [1_u32, 2, 3, 1, 2, 3, 1, 2, 3, 1, 2, 3],
        "recipe" => [10_u32, 20, 11, 20, 21, 22, 16, 13, 20, 30, 17, 31],
    ]
    .unwrap();
    let hits = df![
        "user" => [1_u64, 1, 2, 3, 3, 3, 3, 4],
        "recipe" => [10_u32, 11, 12, 13, 14, 15, 16, 17],
        "group" => ["active"; 8],
    ]
    .unwrap();
    let novelty = df!["recipe" => [10_u32], "novelty" => [1.0]].unwrap();
    let scores = per_person(lists.lazy(), hits.lazy(), novelty.lazy(), 3).unwrap();
    let ndcg = column(&scores, "ndcg");
    let expected = [
        0.9197207891481876,
        0.0,
        0.7653606369886217,
        0.6309297535714575,
    ];
    for (got, want) in ndcg.iter().zip(expected) {
        assert_abs_diff_eq!(*got, want, epsilon = 1e-12);
    }
    assert_eq!(column(&scores, "recall"), [1.0, 0.0, 0.5, 1.0]);
}

#[test]
fn silence_scores_zero() {
    let lists = df!["user" => [9_u64], "place" => [1_u32], "recipe" => [5_u32]].unwrap();
    let hits = df!["user" => [1_u64], "recipe" => [10_u32], "group" => ["active"]].unwrap();
    let novelty = df!["recipe" => [5_u32], "novelty" => [1.0]].unwrap();
    let scores = per_person(lists.lazy(), hits.lazy(), novelty.lazy(), 3).unwrap();
    assert_eq!(column(&scores, "ndcg"), [0.0]);
}

#[test]
fn hits_exclude_the_past_and_the_disliked() {
    let past = ratings(&[(1, 10, 5, 0), (1, 11, 5, 0), (2, 10, 5, 0)]);
    let future = ratings(&[
        (1, 10, 5, 9),
        (1, 12, 5, 9),
        (1, 13, 3, 9),
        (2, 12, 4, 9),
        (3, 12, 4, 9),
    ]);
    let hits = relevant(&past, &future, &config())
        .sort(["user"], Default::default())
        .collect()
        .unwrap();
    let expected = df![
        "user" => [1_u64, 2, 3],
        "recipe" => [12_u32, 12, 12],
        "group" => ["active", "few ratings", "no past"],
    ]
    .unwrap();
    assert!(hits.equals(&expected), "{hits}");
}
