//! What the live rules and knowledge tables say about dishes, and how a request scores and
//! relaxes over a handful of dishes written out by hand.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use assistant::api::Serving;
use assistant::catalogue::{Catalogue, Entry, Kind};
use assistant::domain::Request;
use assistant::limits;
use assistant::meals::Day;
use assistant::pipeline::Pipeline;
use assistant::relaxation::{self, Excess};
use assistant::retrieval::Candidates;
use assistant::taste::Taste;
use filtering::{Choice, Class, Diet, Dish as Held, Verdict, choice_verdict};
use food_counsellor::rules::{Row, Rules};
use rstest::rstest;
use scoring::{earned, missed, shown};
use serde_json::{Value, json};
use sprs::CsMatI;

use crate::SETTINGS;

/// The live rules with every ingredient standing for itself, and the largest time and step count
/// of a handful of dishes as their top.
static RULES: LazyLock<Rules> = LazyLock::new(|| {
    let mut knowledge = SETTINGS.knowledge.clone();
    knowledge.aliases = "no-aliases.csv".into();
    let mut rules = Rules::load(&knowledge).unwrap();
    rules.declared.quantile = 1.0;
    rules
});

static DAY: LazyLock<Day> = LazyLock::new(|| Day {
    defaults: SETTINGS.defaults,
    meals: SETTINGS.meals.clone(),
});

const ANY_LIMIT: [&str; 0] = [];

/// A dish with the given texts: 100 kcal per 100 g, 20 minutes, 3 steps, served as 100 g.
fn dish(name: &str, directions: &str, ingredients: &[&str]) -> Row {
    let names = ingredients.iter().map(|name| (*name).to_owned());
    Row {
        entry: Entry {
            recipe: 0,
            name: name.to_owned(),
            kind: Kind::Main,
            slug: String::new(),
            kcal: 100.0,
            protein: 0.0,
            carbohydrates: 0.0,
            fat: 0.0,
            minutes: Some(20.0),
            steps: 3,
            serving: 100.0,
            serving_source: Serving::Measured,
        },
        ingredients: names.collect(),
        directions: Some(directions.to_owned()),
    }
}

/// What a dish holds by its texts.
fn read(dish: Row) -> Held {
    let mut catalogue = catalogue([dish]);
    let place = catalogue.recipes[0].held as usize;
    catalogue.held.swap_remove(place)
}

/// What a dish of one ingredient holds.
fn held(ingredient: &str) -> Held {
    read(dish("Dish", "Cook.", &[ingredient]))
}

/// The dishes as a catalogue, numbered in order.
fn catalogue(dishes: impl IntoIterator<Item = Row>) -> Catalogue {
    let numbered = (0..).zip(dishes).map(|(recipe, mut dish)| {
        dish.entry.recipe = recipe;
        dish
    });
    RULES.catalogue(numbered.collect()).unwrap()
}

/// The live settings over a catalogue, with models that learned nothing.
fn pipeline(catalogue: Catalogue) -> Pipeline {
    Pipeline {
        catalogue,
        day: DAY.clone(),
        content: CsMatI::zero((0, 0)).into(),
        neutral: SETTINGS.methods.content.clone(),
        taste: Taste::default(),
        config: SETTINGS.pipeline.clone(),
    }
}

/// A request for 100 g portions with every weight at `weight` and the fields of `extra`.
fn request(limits: &[&str], weight: f32, extra: Value) -> Request {
    let fixed = crate::request(weight, json!({"limits": limits, "portion": 100.0}));
    Request {
        limits: fixed.limits,
        portion: fixed.portion,
        ..crate::request(weight, extra)
    }
}

/// Energy spans 100 to 300 kcal, time 10 to 50 minutes and steps 2 to 6.
fn onion_dishes() -> Catalogue {
    let onion = |kcal, minutes, steps| {
        let mut onion = dish("Onion", "Cook.", &["1 onion"]);
        onion.entry.kcal = kcal;
        onion.entry.minutes = Some(minutes);
        onion.entry.steps = steps;
        onion
    };
    catalogue([
        onion(100.0, 10.0, 2),
        onion(200.0, 30.0, 4),
        onion(300.0, 50.0, 6),
    ])
}

#[test]
fn a_dish_named_after_almonds_is_removed_by_a_tree_nut_allergy() {
    // Its ingredient list names no nut, only the dish's name does.
    let ingredients = ["white sugar", "salt", "milk", "egg", "cornstarch"];
    let held = read(dish("Almond Filling", "Stir until thick.", &ingredients));
    assert!(held != Held::unknown() && !held.contained.contains(&Class::TreeNut));
    assert_eq!(
        choice_verdict(Choice::Allergy(Class::TreeNut), &held),
        Verdict::Forbidden
    );
}

#[test]
fn a_ham_glaze_carries_pork() {
    let ingredients = [
        "salt and pepper",
        "butter",
        "cider vinegar",
        "brown sugar",
        "spicy brown mustard",
        "dark molass",
        "rum",
    ];
    let held = read(dish("Annette's Great Ham Glaze", "Simmer.", &ingredients));
    assert!(held.contained.contains(&Class::Pork), "{held:?}");
}

/// Whether `ingredient` is known, surely holds `holds` and surely lacks `lacks`.
fn holds(ingredient: &str, holds: &[Class], lacks: &[Class]) -> bool {
    let held = held(ingredient);
    let contains = |class: &Class| held.contained.contains(class);
    held != Held::unknown() && holds.iter().all(contains) && !lacks.iter().any(contains)
}

#[rstest]
#[case("1 eggplant", &[], &[Class::Egg])]
#[case("bread crumbs", &[Class::Gluten], &[Class::Alcohol])]
#[case("coconut milk", &[Class::TreeNut], &[Class::Dairy])]
#[case("peanut butter", &[Class::Peanut], &[Class::Dairy])]
#[case("crème fraîche", &[Class::Dairy], &[])]
#[case("butter lettuce", &[], &[Class::Dairy])]
fn an_ingredient_holds_what_it_is_made_of_and_not_what_its_name_resembles(
    #[case] food: &str,
    #[case] has: &[Class],
    #[case] lacks: &[Class],
) {
    assert!(holds(food, has, lacks));
}

#[rstest]
#[case::meat(Choice::Diet(Diet::Vegetarian), &["pepperoni", "salami", "italian sausage", "hot dog", "ground venison", "rabbit", "lamb chop"])]
#[case::sea(Choice::Diet(Diet::Vegetarian), &["calamari", "oyster sauce", "catfish", "caesar dressing"])]
#[case(Choice::Diet(Diet::Vegan), &["pesto", "mayo", "naan", "honey"])]
#[case(Choice::Diet(Diet::Halal), &["prosciutto", "bacon grease", "boar", "mirin", "chardonnay", "pale ale"])]
#[case(Choice::Diet(Diet::Kosher), &["catfish fillet", "calamari", "rabbit", "kielbasa", "shark"])]
#[case(Choice::Allergy(Class::Gluten), &["macaroni", "breadcrumb", "pita", "beer", "soy sauce", "toast"])]
#[case(Choice::Allergy(Class::TreeNut), &["pesto", "pinenut", "hazelnut spread", "marzipan"])]
#[case(Choice::Allergy(Class::Peanut), &["peanut butter", "nut", "trail mix"])]
#[case(Choice::Allergy(Class::Sesame), &["hummus", "tahini", "bagel"])]
#[case(Choice::Allergy(Class::Soy), &["mayo", "teriyaki sauce", "tofu", "dark chocolate"])]
#[case(Choice::Allergy(Class::Egg), &["mayo", "lemon curd", "wonton wrapper", "icing"])]
#[case(Choice::Allergy(Class::Dairy), &["pesto", "naan", "cream of mushroom soup", "margarine", "icing"])]
#[case(Choice::Allergy(Class::Fish), &["caesar dressing", "worcestershire sauce", "dashi"])]
#[case(Choice::Allergy(Class::Shellfish), &["calamari", "oyster sauce", "kimchi"])]
fn a_choice_keeps_out_the_foods_it_forbids(#[case] choice: Choice, #[case] foods: &[&str]) {
    let verdicts = foods.iter().map(|food| choice_verdict(choice, &held(food)));
    let offered = foods.iter().zip(verdicts);
    let offered = offered.filter(|(_, verdict)| *verdict != Verdict::Forbidden);
    assert_eq!(offered.collect::<Vec<_>>(), []);
}

#[rstest]
fn a_diet_offers_the_foods_it_accepts(
    #[values(
        (Diet::Halal, "dijon mustard"),
        (Diet::Halal, "beef"),
        (Diet::Halal, "shrimp"),
        (Diet::Kosher, "ground venison"),
        (Diet::Kosher, "salmon"),
        (Diet::Kosher, "pesto")
    )]
    (diet, food): (Diet, &str),
) {
    let verdict = choice_verdict(Choice::Diet(diet), &held(food));
    assert_ne!(verdict, Verdict::Forbidden);
}

#[rstest]
#[case("Gluten-Free Bread", "rice flour", Verdict::Allowed)]
#[case("Gluten-Free Bread", "flour", Verdict::Forbidden)]
#[case("Rice Bread", "rice flour", Verdict::Forbidden)]
#[case("Wheat-Free Bread", "rice flour", Verdict::Forbidden)]
#[case("Bread (Gluten Free Optional)", "flour", Verdict::Forbidden)]
fn a_gluten_free_bread_reaches_the_people_who_need_it_unless_its_list_holds_gluten(
    #[case] name: &str,
    #[case] flour: &str,
    #[case] verdict: Verdict,
) {
    let bake = "Knead the bread dough, then let the bread rise.";
    let held = read(dish(name, bake, &[flour, "salt", "water"]));
    assert_eq!(
        choice_verdict(Choice::Allergy(Class::Gluten), &held),
        verdict
    );
}

#[test]
fn a_tin_of_chili_sends_a_vegetarian_to_the_label() {
    let verdict = choice_verdict(Choice::Diet(Diet::Vegetarian), &held("chili"));
    assert_eq!(verdict, Verdict::Uncertain);
}

#[rstest]
#[case("Couscous Salad", Class::Gluten)]
#[case("Broiled Grouper", Class::Fish)]
#[case("Conch Ceviche", Class::Shellfish)]
fn a_food_that_only_the_name_gives_away_counts(#[case] name: &str, #[case] class: Class) {
    let held = read(dish(name, "Mix.", &["onion", "salt"]));
    assert_eq!(
        choice_verdict(Choice::Allergy(class), &held),
        Verdict::Forbidden
    );
}

#[test]
fn chili_in_the_directions_is_the_pepper() {
    let held = read(dish(
        "Rice",
        "Stir in the chili.",
        &["rice", "chili pepper"],
    ));
    assert_eq!(held, Held::default());
}

#[test]
fn cooking_words_in_the_directions_bring_no_food_into_a_dish() {
    let directions = "Mix the rice, top with salt, roll in a wrap of foil, toast, sprinkle with \
                      freshly ground pepper, peel the potato and stuff it. Add ice.";
    let held = read(dish("Rice", directions, &["rice", "salt", "potato", "ice"]));
    assert_eq!(held, Held::default());
}

/// Nobody buys "as desired", but the rest of the dish is judged as before.
#[test]
fn what_nobody_eats_is_not_an_ingredient_and_hides_no_allergen() {
    let kebab = ["peanut sauce", "toothpick", "chicken", "as desired"];
    let catalogue = catalogue([dish("Kebab", "Grill.", &kebab)]);
    let names = catalogue.ingredients(&catalogue.recipes[0]);
    let names = names.map(|ingredient| ingredient.name.as_str());
    assert!(names.eq(["chicken", "peanut sauce"]));
    let held = catalogue.recipes[0].held as usize;
    assert_eq!(
        catalogue.verdicts[&Choice::Allergy(Class::Peanut)][held],
        Verdict::Forbidden
    );
}

#[test]
fn only_the_religious_diets_say_what_they_cannot_check() {
    let unchecked = |name: &str| {
        let views = limits::views(&RULES.declared.unchecked);
        let view = views.iter().find(|view| view.name == name).unwrap();
        view.unchecked.len()
    };
    assert_eq!(["kosher", "halal", "vegan"].map(unchecked), [3, 2, 0]);
}

#[test]
fn worcestershire_sauce_possibly_holds_fish() {
    // Some brands leave the anchovies out, so only the label can tell.
    let held = held("worcestershire sauce");
    assert!(held != Held::unknown() && held.possible.contains(&Class::Fish));
}

#[test]
fn anchovies_in_the_directions_stop_a_fish_allergy_and_mark_a_vegetarian_dish() {
    let held = read(dish("Pasta", "Add anchovies at the end.", &["pasta"]));
    let verdict = |choice| choice_verdict(choice, &held);
    assert_eq!(verdict(Choice::Allergy(Class::Fish)), Verdict::Forbidden);
    assert_eq!(verdict(Choice::Diet(Diet::Vegetarian)), Verdict::Uncertain);
    assert_eq!(
        held.check_label(&[Choice::Diet(Diet::Vegetarian)]),
        [Class::Fish]
    );
    assert_eq!(verdict(Choice::Allergy(Class::Peanut)), Verdict::Allowed);
}

#[test]
fn peanut_butter_in_the_directions_does_not_mention_dairy() {
    let held = read(dish("Toast", "Spread the peanut butter.", &["salt"]));
    assert!(held.possible.contains(&Class::Peanut));
    assert!(!held.possible.contains(&Class::Dairy));
}

#[test]
fn a_dish_with_an_unread_line_or_without_ingredients_is_unknown() {
    assert_eq!(held("zzyzx syrup"), Held::unknown());
    assert_eq!(held("praline syrup"), Held::unknown());
    assert_eq!(read(dish("Nothing", "Wait.", &[])), Held::unknown());
}

#[test]
fn hand_computed_utilities_match_the_candidates() {
    // The second dish is halfway in each: half of nutrition and half of effort.
    let pipeline = pipeline(onion_dishes());
    let asked = request(&ANY_LIMIT, 1.0, json!({}));
    let candidates = Candidates::new(&pipeline, &asked);
    for (features, want) in candidates.features.iter().zip([2.0, 1.0, 0.0]) {
        let got = shown(earned(candidates.weights.without_taste(), *features));
        assert!((got - want).abs() < 1e-4, "{got} != {want}");
    }
}

/// A dinner is 0.325 and a breakfast 0.275 of the day, whose defaults are 2200 kcal and 55 g of
/// protein. Fat is never asked for here, so it has no target.
#[rstest]
#[case(json!({"left": {"kcal": 1500.0, "protein": 20.0}}), 1500.0, Some(20.0))]
#[case(json!({"left": {"kcal": 1500.0, "protein": 20.0}, "meal": "dinner"}), 715.0, Some(17.875))]
#[case(json!({"left": {"kcal": 300.0, "protein": 20.0}, "meal": "dinner"}), 300.0, Some(17.875))]
#[case(json!({"left": {"kcal": 1500.0, "protein": 20.0}, "meal": "dinner", "day_kcal": 1600.0}), 520.0, Some(17.875))]
#[case(json!({"meal": "breakfast"}), 605.0, None)]
fn a_dish_aims_at_what_is_left_of_the_day_or_at_the_smaller_share_of_a_meal(
    #[case] extra: Value,
    #[case] kcal: f32,
    #[case] protein: Option<f32>,
) {
    let targets = DAY.targets(&request(&ANY_LIMIT, 1.0, extra));
    assert!((targets.kcal.unwrap() - kcal).abs() < 1e-3, "{targets:?}");
    let [got, _, fat] = targets.macros;
    let milli = |grams: f32| (grams * 1000.0).round();
    assert_eq!(got.map(milli), protein.map(milli));
    assert_eq!(fat, None);
}

#[test]
fn only_the_ratios_of_the_weights_count() {
    let pipeline = pipeline(onion_dishes());
    let misses = |weight: f32| -> Vec<u64> {
        let candidates = Candidates::new(&pipeline, &request(&ANY_LIMIT, weight, json!({})));
        let missed = |features: &_| missed(candidates.weights, *features);
        candidates.features.iter().map(missed).collect()
    };
    assert_eq!(misses(1.0), misses(3.0));
}

#[test]
fn a_dish_over_the_time_left_is_offered_by_its_excess() {
    // The second exceeds the 30 minutes by 30 and the third by 10. The first fits, and the limit
    // forbids the egg, so neither is offered.
    let timed = |ingredient, minutes| {
        let mut timed = dish("Dish", "Cook.", &[ingredient]);
        timed.entry.minutes = Some(minutes);
        timed
    };
    let pipeline = pipeline(catalogue([
        timed("1 onion", 20.0),
        timed("1 onion", 60.0),
        timed("1 onion", 40.0),
        timed("1 egg", 45.0),
    ]));
    let asked = request(&["no_egg"], 1.0, json!({"max_minutes": 30.0}));
    let candidates = Candidates::new(&pipeline, &asked);
    let over = |recipe, minutes| Excess {
        recipe,
        minutes,
        kcal: 0,
    };
    assert_eq!(
        relaxation::over_budget(&candidates, &asked),
        [over(2, 10), over(1, 30)]
    );
}

/// The ingredients of each vegetarian dish that one swap makes of `dish`.
fn vegetarian_swaps(dish: Row) -> Vec<BTreeSet<String>> {
    let pipeline = pipeline(catalogue([dish]));
    let asked = request(&["vegetarian"], 1.0, json!({}));
    let candidates = Candidates::new(&pipeline, &asked);
    relaxation::swapped(&candidates, &asked)
        .map(|(dish, _)| {
            let ingredients = pipeline.catalogue.ingredients(&dish);
            ingredients.map(|used| used.name.clone()).collect()
        })
        .collect()
}

#[test]
fn a_swap_makes_a_beef_broth_soup_vegetarian_and_lists_the_substitute() {
    let soup = dish(
        "Beef Broth Soup",
        "Simmer everything.",
        &["beef broth", "onion", "carrot"],
    );
    let swapped = ["vegetable broth", "onion", "carrot"].map(str::to_owned);
    assert_eq!(vegetarian_swaps(soup), [BTreeSet::from(swapped)]);
}

#[test]
fn a_swap_is_not_offered_while_the_dish_still_holds_or_mentions_meat() {
    let bacon = dish(
        "Smoky Soup",
        "Simmer everything.",
        &["beef broth", "bacon", "onion"],
    );
    assert_eq!(vegetarian_swaps(bacon), []);
    let topped = dish(
        "Soup With Beef",
        "Serve with beef on top.",
        &["beef broth", "onion"],
    );
    assert_eq!(vegetarian_swaps(topped), []);
}

#[test]
fn every_swap_substitute_is_fully_known() {
    let unknown: BTreeSet<&str> = RULES
        .declared
        .swaps
        .values()
        .map(String::as_str)
        .filter(|to| RULES.ingredient(to) == Held::unknown())
        .collect();
    assert!(unknown.is_empty(), "{unknown:?} have an uncovered word");
}

#[rstest]
#[case("tomato", "tomato", true)]
#[case("cherry tomato", "tomato", true)]
#[case("long grain rice", "rice", true)]
#[case("boneless chicken breast", "chicken breast", true)]
#[case("tomato paste", "tomato", false)]
#[case("rice vinegar", "rice", false)]
#[case("licorice", "rice", false)]
#[case("peanut butter", "butter", false)]
#[case("almond milk", "milk", false)]
fn an_ingredient_at_home_goes_by_every_shorter_name_of_the_same_food(
    #[case] name: &str,
    #[case] kind: &str,
    #[case] same: bool,
) {
    assert_eq!(RULES.foods.names(name).contains(kind), same);
}
