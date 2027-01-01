//! What is at home decides what to cook: owned ingredients compare by canonical name, food that
//! would spoil comes first, and it may bring yesterday's dish back.

use assistant::api::{Answer, Stock};
use serde_json::json;

use crate::{FIXTURE, fixture, request};

#[test]
fn an_alias_in_the_fridge_counts_as_its_canonical_name_in_ranking_and_split() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = fixture::settings(&dir);
    let aliases = dir.path().join("aliases.csv");
    std::fs::write(&aliases, "name,canonical,image\ntomatoes,tomato,tomato\n").unwrap();
    settings.knowledge.aliases = aliases;
    let (assistant, _) = fixture::assistant(&settings, &dir);

    let pantry_only = json!({"pantry": 1.0, "taste": 0, "nutrition": 0, "effort": 0, "novelty": 0});
    let answer = |pantry| {
        let request = request(0.0, json!({"pantry": pantry, "weights": pantry_only}));
        assistant.answer(&request).unwrap()
    };
    let dishes = answer(json!({"tomatoes": 0})).dishes;
    let uses = |item: &String| item.ends_with("tomato");
    assert!(!dishes.is_empty() && dishes.iter().all(|dish| dish.uses.iter().any(uses)));
    // The pantry keeps the person's own names; everything else is the same.
    let own_names = |answer: Answer| {
        let text = serde_json::to_string(&answer).unwrap();
        text.replace("\"tomatoes\"", "\"tomato\"")
    };
    assert_eq!(
        own_names(answer(json!({"tomatoes": 0}))),
        own_names(answer(json!({"tomato": 0})))
    );
    let without = answer(json!({})).dishes;
    assert!(!without.iter().all(|dish| dish.missing.iter().any(uses)));
}

/// The person cooked a chicken dish yesterday and the rest of what they bought is still there. The
/// chicken has one day left, so the same dish comes first again; once nothing would spoil, it does
/// not.
#[test]
fn food_about_to_spoil_comes_first_and_may_bring_back_yesterdays_dish() {
    let (_, assistant, _) = &*FIXTURE;
    let ask = |chicken: u32| {
        let pantry = json!({
            "chicken breast": chicken, "bread crumb": 40, "olive oil": 40, "paprika": 40,
        });
        let eaten = json!([{"recipe": 107, "days": 1}]);
        let request = json!({"meal": "dinner", "pantry": pantry, "eaten": eaten});
        assistant.answer(&crate::request(1.0, request)).unwrap()
    };
    let chicken = |days_left| Stock {
        name: "chicken breast".to_owned(),
        days_left: Some(days_left),
    };
    let answer = ask(1);
    assert_eq!(answer.pantry[0], chicken(1));
    let first = &answer.dishes[0];
    assert!(first.stock.contains(&chicken(1)), "{first:?}");
    let spoils = "Uses up your chicken breast (1 day left)";
    assert!(first.reason.starts_with(spoils), "{first:?}");
    assert!(
        first.reason.contains("You had this yesterday."),
        "{first:?}"
    );
    assert_eq!(first.recipe, 107, "{first:?}");

    let spoiled = ask(9);
    assert_eq!(spoiled.pantry[0], chicken(-7));
    assert!(spoiled.dishes.iter().all(|dish| dish.recipe != 107));
}
