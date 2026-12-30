//! What is at home decides what to cook: owned ingredients compare by canonical name, food that
//! would spoil comes first, and it may bring yesterday's dish back.

mod support;

use std::collections::BTreeMap;

use assistant::api::Stock;
use assistant::domain::Request;
use serde_json::json;

/// A request that weighs only the pantry, where everything was bought today.
fn request(pantry: &[&str]) -> Request {
    let pantry: BTreeMap<_, _> = pantry.iter().map(|food| (food, 0)).collect();
    serde_json::from_value(json!({
        "pantry": pantry,
        "weights": {"taste": 0.0, "nutrition": 0.0, "effort": 0.0, "pantry": 1.0, "novelty": 0.0}
    }))
    .expect("request")
}

#[test]
fn an_alias_in_the_fridge_counts_as_its_canonical_name_in_ranking_and_split() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = support::fixture_settings(&dir);
    let aliases = dir.path().join("aliases.csv");
    std::fs::write(&aliases, "name,canonical,image\ntomatoes,tomato,tomato\n").unwrap();
    settings.knowledge.aliases = aliases;
    let (assistant, ..) = support::assistant_from(&settings, &dir);

    let answer = |pantry| assistant.answer(&request(pantry)).unwrap();
    let written = |answer| serde_json::to_value(answer).unwrap();
    let dishes = answer(&["tomatoes"]).dishes;
    let uses = |item: &String| item.ends_with("tomato");
    assert!(!dishes.is_empty() && dishes.iter().all(|dish| dish.uses.iter().any(uses)));
    // The pantry keeps the person's own names; everything else is the same.
    let own_names = |answer| {
        let text: String = serde_json::to_string(&written(answer)).unwrap();
        text.replace("\"tomatoes\"", "\"tomato\"")
    };
    assert_eq!(
        own_names(answer(&["tomatoes"])),
        own_names(answer(&["tomato"]))
    );
    let without = answer(&[]).dishes;
    assert!(!without.iter().all(|dish| dish.missing.iter().any(uses)));
}

/// The person cooked a chicken dish yesterday and the rest of what they bought is still there. The
/// chicken has one day left, so the same dish comes first again; once nothing would spoil, it does
/// not.
#[test]
fn food_about_to_spoil_comes_first_and_may_bring_back_yesterdays_dish() {
    let dir = tempfile::tempdir().unwrap();
    let settings = support::fixture_settings(&dir);
    let (assistant, ..) = support::assistant_from(&settings, &dir);
    let weights = assistant.defaults().weights;
    let ask = |pantry: serde_json::Value| {
        let eaten = json!([{"recipe": 107, "days": 1}]);
        let request =
            json!({"weights": weights, "meal": "dinner", "pantry": pantry, "eaten": eaten});
        let request: Request = serde_json::from_value(request).unwrap();
        assistant.answer(&request).unwrap()
    };
    let rest = json!({"chicken breast": 1, "bread crumb": 40, "olive oil": 40, "paprika": 40});
    let answer = ask(rest);
    let stock = |name: &str, days_left| Stock {
        name: name.to_owned(),
        days_left: Some(days_left),
    };
    assert_eq!(answer.pantry[0], stock("chicken breast", 1));
    let first = &answer.dishes[0];
    assert!(
        first.stock.contains(&stock("chicken breast", 1)),
        "{first:?}"
    );
    assert!(
        first
            .reason
            .starts_with("Uses up your chicken breast (1 day left)")
    );
    assert_eq!(first.recipe, 107, "{first:?}");
    assert!(
        first.reason.contains("You had this yesterday."),
        "{first:?}"
    );

    let spoiled =
        ask(json!({"chicken breast": 9, "bread crumb": 40, "olive oil": 40, "paprika": 40}));
    assert_eq!(spoiled.pantry[0], stock("chicken breast", -7));
    assert!(spoiled.dishes.iter().all(|dish| dish.recipe != 107));
}
