//! The assistant over the course fixture: that its answers carry out what the proved crates
//! decide, and that the sentences it writes are true of the data.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use assistant::Assistant;
use assistant::api::RelaxationKind;
use assistant::catalogue::{Kind, Swap};
use assistant::domain::{Change, Critique, LIKED_FROM, Request, Stars, Verdict};
use filtering::{Choice, Verdict as Decision, person_verdict, portion_kcal};
use food_counsellor::data::Tables;
use food_counsellor::pack;
use food_counsellor::rules::Rules;
use food_counsellor::settings::Settings;
use itertools::{Itertools, iproduct, izip};
use polars::prelude::DataType;
use serde_json::{Value, json};
use support::{assistant_from, fixture_settings};

static FIXTURE: LazyLock<(Settings, Assistant, Tables)> = LazyLock::new(|| {
    let dir = tempfile::tempdir().unwrap();
    let settings = fixture_settings(&dir);
    let (assistant, tables, _) = assistant_from(&settings, &dir);
    (settings, assistant, tables)
});

static RULES: LazyLock<Rules> = LazyLock::new(|| Rules::load(&FIXTURE.0.knowledge).unwrap());

/// A request with the assistant's own weights and the fields of `extra`.
fn request(assistant: &Assistant, extra: Value) -> Request {
    let mut request = json!({"weights": assistant.defaults().weights});
    let fields = request.as_object_mut().unwrap();
    fields.extend(extra.as_object().cloned().unwrap());
    serde_json::from_value(request).unwrap()
}

fn verdicts(ratings: &[(u32, u8)]) -> Vec<Verdict> {
    ratings
        .iter()
        .map(|&(recipe, stars)| Verdict {
            recipe,
            stars: Stars::try_new(stars).unwrap(),
        })
        .collect()
}

fn left(kcal: Option<f32>) -> Value {
    kcal.map_or(Value::Null, |kcal| json!({"kcal": kcal}))
}

/// A spread of requests: limit sets, energy and time limits, and rating histories.
fn sweep(assistant: &Assistant) -> Vec<Request> {
    let limits: [&[&str]; 4] = [&[], &["vegetarian"], &["halal"], &["no_dairy", "no_gluten"]];
    let kcal = [None, Some(700.0), Some(250.0), Some(0.0)];
    let histories: [&[(u32, u8)]; 3] = [
        &[],
        &[(3, 5), (10, 4), (20, 5)],
        &[(3, 5), (10, 4), (20, 5), (40, 4), (55, 5), (60, 1)],
    ];
    let wide = iproduct!([None], limits, kcal, [None, Some(20.0)], histories);
    // One meal and tight energy and time limits leave few dishes, so a limit can empty the list
    // and a swap can fill it.
    let meals = [None, Some("dinner"), Some("dessert")];
    let limits: [&[&str]; 5] = [
        &["no_dairy"],
        &["vegan"],
        &["vegetarian"],
        &["kosher"],
        &["no_soy"],
    ];
    let kcal = [60.0, 100.0, 150.0, 250.0].map(Some);
    let minutes = [None, Some(10.0), Some(20.0), Some(30.0)];
    let none: [&[(u32, u8)]; 1] = [&[]];
    let tight = iproduct!(meals, limits, kcal, minutes, none);
    wide.chain(tight)
        .map(|(meal, limits, kcal, minutes, history)| {
            let extra = json!({
                "meal": meal,
                "limits": limits,
                "left": left(kcal),
                "max_minutes": minutes,
                "verdicts": verdicts(history),
            });
            request(assistant, extra)
        })
        .collect()
}

/// The filter, the pick and the relaxation are proved on what they are given. This checks that
/// an answer is what they returned: no dish on the page breaks a limit of the request, the
/// trace explains the same list, and the shopping list is what its dishes miss.
#[test]
fn an_answer_shows_what_the_stages_decided() {
    let (_, assistant, _) = &*FIXTURE;
    let all = &assistant.pipeline.catalogue;
    let catalogue = &all.recipes;
    let held = |place: u32| &all.held[place as usize];
    let swaps = all
        .swaps
        .iter()
        .map(|Swap { from, to, .. }| {
            format!("No dish fits. With {to} instead of {from}, this one does.")
        })
        .collect_vec();
    let mut seen = BTreeMap::from([("listed", 0), ("swap", 0), ("over", 0)]);
    for request in sweep(assistant) {
        let limits = request.limits.iter().copied().collect_vec();
        let forbidden = |recipe: u32| {
            person_verdict(&limits, held(catalogue[recipe as usize].held)) == Decision::Forbidden
        };
        let answer = assistant.answer(&request).unwrap();
        for dish in &answer.dishes {
            let row = &catalogue[dish.recipe as usize];
            assert!(!forbidden(dish.recipe), "{} breaks a limit", dish.name);
            let kcal = portion_kcal(row.kcal.ceil() as u32, 100) as f32;
            assert!(
                request
                    .left
                    .is_none_or(|left| kcal <= left.kcal.into_inner())
            );
            let most = request.max_minutes.map(|most| most.into_inner());
            assert!(most.is_none_or(|most| row.minutes.is_some_and(|minutes| minutes <= most)));
            *seen.get_mut("listed").unwrap() += 1;
        }
        if let Some(relaxation) = &answer.relaxation {
            assert!(answer.dishes.is_empty(), "a relaxation beside a list");
            match relaxation.kind {
                RelaxationKind::Swap => {
                    assert!(
                        swaps.contains(&relaxation.message),
                        "{}",
                        relaxation.message
                    );
                    *seen.get_mut("swap").unwrap() += 1;
                }
                RelaxationKind::Thresholds => {
                    let message = &relaxation.message;
                    assert!(
                        message.starts_with("No dish fits. This one is "),
                        "{message}"
                    );
                    assert!(!relaxation.dishes.iter().any(|dish| forbidden(dish.recipe)));
                    *seen.get_mut("over").unwrap() += 1;
                }
            }
        }

        let stages = assistant.trace(&request).unwrap().stages;
        let left = stages.iter().map(|stage| stage.dishes as usize);
        let left = left.collect_vec();
        assert!(
            left.is_sorted_by(|before, after| before >= after),
            "{left:?}"
        );
        assert_eq!((left[0], left[3]), (catalogue.len(), answer.dishes.len()));

        for name in assistant.at_home(&request) {
            let verdict = person_verdict(&limits, &RULES.ingredient(&name));
            assert_eq!(verdict, Decision::Allowed, "{name} is assumed at home");
        }
        let plan = assistant.plan(&request).unwrap();
        let missed: BTreeSet<&String> = plan.dishes.iter().flat_map(|dish| &dish.missing).collect();
        let shopping = plan.shopping.iter().map(|line| &line.ingredient);
        assert_eq!(
            shopping.sorted().collect_vec(),
            missed.into_iter().collect_vec()
        );
    }
    assert!(seen.values().all(|&count| count > 0), "{seen:?}");
}

/// Each user's ratings as a verdict history, latest first.
fn user_histories(tables: &Tables) -> Vec<Vec<(u32, u8)>> {
    let number = |name: &str| {
        let column = tables.ratings.column(name).unwrap();
        let column = column.cast(&DataType::Int64).unwrap();
        column.i64().unwrap().into_no_null_iter().collect_vec()
    };
    izip!(
        number("user"),
        number("date"),
        number("recipe"),
        number("stars")
    )
    .sorted_by_key(|&(user, date, recipe, _)| (user, std::cmp::Reverse(date), recipe))
    .map(|(user, _, recipe, stars)| (user, (recipe as u32, stars as u8)))
    .into_group_map()
    .into_values()
    .collect()
}

/// The count and the liked dish of a "N people who liked X also liked this." reason.
fn co_liker_reason(reason: &str) -> Option<(usize, &str)> {
    let body = reason.strip_suffix(" also liked this.")?;
    let (count, rest) = body.split_once(' ')?;
    let name = rest
        .strip_prefix("people who liked ")
        .or_else(|| rest.strip_prefix("person who liked "))?;
    Some((count.parse().ok()?, name))
}

#[test]
fn counterfactual_and_people_reasons_hold_when_rechecked() {
    let (_, assistant, tables) = &*FIXTURE;
    let histories = user_histories(tables);
    let liked_by_both = |first: u32, second: u32| {
        let likes = |history: &&Vec<(u32, u8)>, dish: u32| {
            let mut ratings = history.iter();
            ratings.any(|&(recipe, stars)| recipe == dish && stars >= LIKED_FROM)
        };
        let people = histories.iter();
        people
            .filter(|person| likes(person, first) && likes(person, second))
            .count()
    };
    let asked = histories
        .iter()
        .map(|history| request(assistant, json!({"verdicts": verdicts(history)})));
    let names = tables.recipes.column("name").unwrap().str().unwrap();
    let mut counterfactual = 0;
    for request in sweep(assistant).into_iter().chain(asked) {
        let liked = |name: &str| -> u32 {
            let mut liked = request
                .verdicts
                .iter()
                .filter(|verdict| verdict.stars.into_inner() >= 4)
                .map(|verdict| verdict.recipe);
            liked
                .find(|&recipe| names.get(recipe as usize) == Some(name))
                .expect("the reason names a dish the person rated at four stars or more")
        };
        for dish in &assistant.answer(&request).unwrap().dishes {
            if let Some(rest) = dish.reason.strip_prefix("Suggested because you liked ") {
                counterfactual += 1;
                let cause = liked(rest.split(';').next().unwrap());
                let mut rerun = request.clone();
                rerun.verdicts.retain(|verdict| verdict.recipe != cause);
                let without = assistant.answer(&rerun).unwrap().dishes;
                let kept = without.iter().any(|shown| shown.recipe == dish.recipe);
                assert!(!kept, "the rerun keeps {}", dish.name);
            } else if let Some((count, name)) = co_liker_reason(&dish.reason) {
                assert_eq!(
                    count,
                    liked_by_both(liked(name), dish.recipe),
                    "{}",
                    dish.reason
                );
            }
        }
    }
    assert!(counterfactual > 0, "no counterfactual reason in the sweep");
}

#[test]
fn critiques_state_the_exact_gain_for_each_change() {
    let (_, assistant, _) = &*FIXTURE;
    let catalogue = &assistant.pipeline.catalogue.recipes;
    let mut checked = 0;
    for (bar, change) in iproduct!(
        [3_u32, 10, 20, 40, 55],
        [Change::Lighter, Change::LessFat, Change::Quicker]
    ) {
        let request = Request {
            critique: Some(Critique {
                recipe: bar,
                change,
            }),
            ..request(assistant, json!({}))
        };
        let criticised = &catalogue[bar as usize];
        let portion = |per_100: f32| per_100 * criticised.serving / 100.0;
        for dish in &assistant.answer(&request).unwrap().dishes {
            let (gain, unit, word) = match change {
                Change::Lighter => {
                    let gain = portion(criticised.kcal) - dish.portion_kcal;
                    (gain, " kcal", "lighter per portion")
                }
                Change::LessFat => {
                    let gain = portion(criticised.fat) - dish.fat;
                    (gain, " g", "less fat per portion")
                }
                Change::Quicker => {
                    let gain = criticised.minutes.unwrap() - dish.minutes.unwrap();
                    (gain, " minutes", "quicker")
                }
            };
            assert!(
                gain > 0.0,
                "{} is no better than {}",
                dish.name,
                criticised.name
            );
            let amount = match gain < 1.0 {
                true => "a little".to_owned(),
                false => format!("{}{unit}", gain.round() as u32),
            };
            let reason = format!("Like {}, but {amount} {word}.", criticised.name);
            assert_eq!(dish.reason, reason, "{}", dish.name);
            checked += 1;
        }
    }
    assert!(checked > 0, "no critique produced a dish to check");
}

#[test]
fn a_search_matches_every_word_and_puts_the_prefix_then_the_shorter_name_first() {
    let (_, assistant, _) = &*FIXTURE;
    let names = |text: &str| {
        let found = assistant.find(text).into_iter();
        found.map(|dish| dish.name.to_lowercase()).collect_vec()
    };
    let poke = names("POKE cake");
    assert!(!poke.is_empty() && names("  ").is_empty() && names("e").len() <= 10);
    assert!(
        poke.iter()
            .all(|name| name.contains("poke") && name.contains("cake"))
    );
    assert!(poke.is_sorted_by_key(|name| (!name.starts_with("poke cake"), name.chars().count())));
}

#[test]
fn the_taste_history_takes_the_latest_verdicts_first() {
    let (settings, ..) = &*FIXTURE;
    let taste = &settings.methods.taste;
    let ratings = (1..=50).map(|recipe| (recipe, 5 - recipe as u8 % 2 * 3));
    let history = taste.history(&verdicts(&ratings.collect_vec()));
    let liked = (2..).step_by(2).take(taste.history.get());
    assert_eq!(history, liked.collect_vec());
}

#[test]
fn a_missing_model_is_an_error_that_names_the_training_command() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = fixture_settings(&dir);
    let mut tables = Tables::build(&settings).unwrap();
    tables.save(&settings).unwrap();
    settings.model.weights = dir.path().join("absent.bpk");
    let error = pack::load(&settings).expect_err("load must fail without a model");
    assert!(error.to_string().contains("train"), "{error}");
}

#[test]
fn leaving_one_rating_out_ranks_like_a_request_that_never_had_it() {
    let (_, assistant, _) = &*FIXTURE;
    let pipeline = &assistant.pipeline;
    let ratings = [(2, 5), (4, 5), (6, 4), (8, 1), (10, 5)];
    let all = request(assistant, json!({"verdicts": verdicts(&ratings)}));
    let candidates = pipeline.retrieve(&all);
    let kept = pipeline.rank(&candidates, &all).unwrap().kept;
    for (dish, _) in ratings {
        let rest = ratings.into_iter().filter(|(rated, _)| *rated != dish);
        let rest = json!({"verdicts": verdicts(&rest.collect_vec())});
        let never = pipeline.rank(&candidates, &request(assistant, rest));
        let without = pipeline.rank_without(&candidates, &all, &kept, dish);
        let (never, without) = (never.unwrap(), without.unwrap());
        assert!(without.kept.contains(&dish));
        assert_eq!(without.dishes, never.dishes, "without dish {dish}");
    }
}

#[test]
fn a_missing_or_damaged_packed_file_is_an_error_that_names_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let absent = dir.path().join("absent.bin");
    let damaged = dir.path().join("damaged.bin");
    std::fs::write(&damaged, [255; 40]).unwrap();
    for path in [absent, damaged] {
        let error = pack::open(&path).expect_err("no assistant to open");
        assert!(error.to_string().contains("pack"), "{error}");
    }
}

#[test]
fn unknown_limits_and_dishes_are_faults_of_the_request() {
    let (_, assistant, _) = &*FIXTURE;
    assert!(Choice::try_from("kosher".to_owned()).is_ok());
    let error = serde_json::from_value::<Choice>(json!("kosherish")).unwrap_err();
    assert!(error.to_string().contains("kosherish"), "{error}");
    let verdict = request(assistant, json!({"verdicts": verdicts(&[(9_999, 5)])}));
    assert_eq!(assistant.answer(&verdict).unwrap_err().recipe, 9_999);
    let eaten = request(assistant, json!({"eaten": [{"recipe": 9_999, "days": 1}]}));
    assert_eq!(assistant.answer(&eaten).unwrap_err().recipe, 9_999);
    let critique = Request {
        critique: Some(Critique {
            recipe: 9_999,
            change: Change::Quicker,
        }),
        ..request(assistant, json!({}))
    };
    assert_eq!(assistant.plan(&critique).unwrap_err().recipe, 9_999);
}

#[test]
#[ignore = "needs the prepared artifacts and a trained model"]
fn real_catalogue_top_ten_never_scales_a_dish_below_a_hundred_grams() {
    let mut settings = Settings::load(Path::new("settings.toml")).unwrap();
    settings.pipeline.k = 10;
    let assistant = pack::load(&settings).unwrap();
    let request = request(&assistant, json!({"left": left(Some(700.0))}));
    let answer = assistant.answer(&request).unwrap();
    assert_eq!(answer.dishes.len(), 10);
    assert!(answer.dishes.iter().all(|dish| dish.grams >= 100.0));
}

/// A dish eaten today gives way to another, but only at the weight the person set, and it is back
/// once enough days have passed. It is never removed for having been eaten.
#[test]
fn a_dish_eaten_today_gives_way_and_comes_back_with_time() {
    let (_, assistant, _) = &*FIXTURE;
    let ask = |novelty: f32, eaten: &[(u32, u32)]| {
        let eaten = eaten
            .iter()
            .map(|(recipe, days)| json!({"recipe": recipe, "days": days}));
        let eaten = eaten.collect_vec();
        let weights =
            json!({"taste": 0, "nutrition": 1, "effort": 1, "pantry": 0, "novelty": novelty});
        let request = request(
            assistant,
            json!({"weights": weights, "eaten": eaten, "left": left(Some(700.0))}),
        );
        let candidates = assistant.pipeline.retrieve(&request);
        assistant.pipeline.rank(&candidates, &request).unwrap()
    };
    let first = ask(3.0, &[]).dishes[0];
    let after = ask(3.0, &[(first, 0)]);
    assert!(!after.dishes.contains(&first));
    assert!(after.kept.contains(&first));
    assert_eq!(ask(3.0, &[(first, 90)]).dishes[0], first);
    assert_eq!(ask(0.0, &[(first, 0)]).dishes, ask(0.0, &[]).dishes);
}

#[test]
fn only_a_disliked_dish_never_comes_back() {
    let (_, assistant, _) = &*FIXTURE;
    let ratings = [(3, 5), (8, 3), (9, 2), (12, 1)];
    let request = request(assistant, json!({"verdicts": verdicts(&ratings)}));
    let kept = assistant
        .pipeline
        .rank(&assistant.pipeline.retrieve(&request), &request);
    let kept = kept.unwrap().kept;
    let back = ratings.map(|(dish, _)| kept.contains(&dish));
    assert_eq!(back, [true, true, false, false]);
}

/// A drink or a cake is neither a dinner nor a snack, whatever else speaks for it, and each has a
/// choice of its own. "Like this, but" stays with the kind of the dish it starts from.
#[test]
fn a_meal_offers_only_the_kinds_of_dishes_it_is_made_of() {
    let (settings, assistant, _) = &*FIXTURE;
    let kinds = |extra| -> BTreeSet<Kind> {
        let request = request(assistant, extra);
        let ranking = assistant
            .pipeline
            .rank(&assistant.pipeline.retrieve(&request), &request);
        let kept = ranking.unwrap().kept.into_iter();
        kept.map(|dish| assistant.pipeline.catalogue.recipes[dish as usize].kind)
            .collect()
    };
    let dinner = kinds(json!({"meal": "dinner"}));
    assert_eq!(dinner, settings.meals.dinner.kinds);
    assert_eq!(kinds(json!({"meal": "dessert"})), [Kind::Dessert].into());
    assert_eq!(kinds(json!({"meal": "drink"})), [Kind::Drink].into());
    for meal in [dinner.clone(), kinds(json!({"meal": "snack"}))] {
        assert!(meal.is_disjoint(&[Kind::Dessert, Kind::Drink].into()));
    }
    assert!(kinds(json!({})).is_superset(&dinner));
    let recipes = assistant.pipeline.catalogue.recipes.iter();
    let sweets = recipes.filter(|recipe| recipe.kind == Kind::Dessert);
    let richest = sweets.max_by(|one, other| one.kcal.total_cmp(&other.kcal));
    let cake = json!({"recipe": richest.unwrap().recipe, "change": "lighter"});
    let cake = json!({"meal": "dinner", "critique": cake});
    assert_eq!(kinds(cake), BTreeSet::from([Kind::Dessert]));
}
