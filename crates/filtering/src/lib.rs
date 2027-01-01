//! The filtering stage of the recommender: which candidates a request removes.
//!
//! A dish holds a food class surely, possibly or not at all. A limit is a list of generators, each of which turns how
//! surely a dish holds a class into a verdict, and the limit's verdict is the worst of theirs. Joining two limits
//! therefore meets their verdicts, so a diet is written as the diets it includes followed by its own generators, and a
//! person's choices are judged together.
//!
//! A candidate stays when [`person_verdict`] does not forbid its dish and every [`Rule`] of the request permits it.
//! Energy and time may be relaxed; a diet or an allergy never is. The names the knowledge tables, the profile and the
//! API use come with the `derives` feature, which is off for the proofs.
#[cfg(feature = "derives")]
mod names;

use vstd::contrib::auto_spec;
use vstd::prelude::*;

verus! {

broadcast use {
    vstd::laws_eq::axiom_structural_obeys_concrete_eq,
    vstd::std_specs::iter::map_postcondition,
};

/// The food classes of the knowledge tables.
#[derive(Clone, Copy, PartialEq, Eq, StructuralEq)]
#[cfg_attr(
    feature = "derives",
    derive(Debug, PartialOrd, Ord, serde::Serialize, serde::Deserialize, strum::Display, strum::EnumString, strum::VariantArray),
    serde(rename_all = "snake_case"),
    strum(serialize_all = "snake_case")
)]
pub enum Class {
    Pork,
    RedMeat,
    Poultry,
    Fish,
    FinlessFish,
    Shellfish,
    AmphibianReptile,
    /// A mammal that fails the kosher rule of cloven hooves although it is no pig, as horse and rabbit do.
    Uncloven,
    Blood,
    Gelatin,
    Insect,
    Cricket,
    Dairy,
    Egg,
    Honey,
    Alcohol,
    AlcoholTrace,
    Gluten,
    Peanut,
    TreeNut,
    Soy,
    Sesame,
}

/// How surely a dish holds a class: its ingredients contain it, only some products of them do, or none does.
#[derive(Clone, Copy, PartialEq, Eq, StructuralEq)]
#[cfg_attr(feature = "derives", derive(Debug))]
pub enum Holds {
    Surely,
    Possibly,
    Not,
}

/// What limits make of a dish, from worst to best.
#[derive(Clone, Copy, PartialEq, Eq, StructuralEq)]
#[cfg_attr(feature = "derives", derive(Debug, serde::Serialize, serde::Deserialize))]
pub enum Verdict {
    Forbidden,
    Uncertain,
    Allowed,
}

/// The worse of two verdicts.
#[auto_spec]
pub fn meet(a: Verdict, b: Verdict) -> (v: Verdict) {
    match (a, b) {
        (Verdict::Forbidden, _) | (_, Verdict::Forbidden) => Verdict::Forbidden,
        (Verdict::Uncertain, _) | (_, Verdict::Uncertain) => Verdict::Uncertain,
        _ => Verdict::Allowed,
    }
}

/// The worst of many verdicts; nothing speaks against a dish that nobody judges.
pub open spec fn worst(verdicts: Seq<Verdict>) -> Verdict {
    if verdicts.contains(Verdict::Forbidden) {
        Verdict::Forbidden
    } else if verdicts.contains(Verdict::Uncertain) {
        Verdict::Uncertain
    } else {
        Verdict::Allowed
    }
}

/// Judging two lists together meets their verdicts.
pub proof fn joining_meets(a: Seq<Verdict>, b: Seq<Verdict>)
    ensures
        worst(a + b) == meet(worst(a), worst(b)),
{
    broadcast use vstd::seq_lib::lemma_seq_concat_contains_all_elements;

}

/// A caller that keeps the verdict of each choice on a dish gets the [`person_verdict`] by meeting them one after the
/// other, starting from `Allowed`.
pub proof fn one_more_verdict_meets(judged: Seq<Verdict>, next: Verdict)
    ensures
        worst(Seq::empty()) is Allowed,
        worst(judged.push(next)) == meet(worst(judged), next),
{
    assert(seq![next][0] == next);
    assert(judged.push(next) == judged + seq![next]);
    joining_meets(judged, seq![next]);
}

/// The standard `contains`, for a type whose `==` is equality of values.
fn among<T: PartialEq>(all: &[T], x: T) -> (found: bool)
    requires
        vstd::laws_eq::obeys_concrete_eq::<T>(),
    ensures
        found == all@.contains(x),
{
    proof {
        reveal(vstd::laws_eq::obeys_concrete_eq);
        assert(all@.contains(x) ==> all[all@.index_of(x)] == x);
    }
    all.contains(&x)
}

fn worst_of(verdicts: Vec<Verdict>) -> (v: Verdict)
    ensures
        v == worst(verdicts@),
{
    match (among(&verdicts, Verdict::Forbidden), among(&verdicts, Verdict::Uncertain)) {
        (true, _) => Verdict::Forbidden,
        (false, true) => Verdict::Uncertain,
        (false, false) => Verdict::Allowed,
    }
}

/// Classes forbidden together: a dish breaks the combination only when it holds all of them.
#[derive(Clone, Copy)]
#[cfg_attr(feature = "derives", derive(Debug, PartialEq, Eq, PartialOrd, Ord))]
pub enum Combination {
    Alone(Class),
    With(Class, Class),
}

/// What one class or combination does to a dish.
#[derive(Clone, Copy)]
#[cfg_attr(feature = "derives", derive(Debug, PartialEq, Eq, PartialOrd, Ord))]
pub enum Generator {
    /// Forbids a dish that surely holds the combination, leaves one that possibly does uncertain.
    No(Combination),
    /// Leaves a dish that may hold the class uncertain: the texts forbid it only by its source.
    Sourced(Class),
    /// Forbids a dish that may hold the class.
    Allergy(Class),
}

/// A dish as the knowledge tables give it: the classes its ingredients contain, and those they possibly contain.
#[cfg_attr(
    feature = "derives",
    derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)
)]
pub struct Dish {
    pub contained: Vec<Class>,
    pub possible: Vec<Class>,
}

/// How surely `d` holds `k`.
#[verifier::allow_in_spec]
pub fn holds(d: &Dish, k: Class) -> (h: Holds)
    returns
        (if d.contained@.contains(k) {
            Holds::Surely
        } else if d.possible@.contains(k) {
            Holds::Possibly
        } else {
            Holds::Not
        }),
{
    match (among(&d.contained, k), among(&d.possible, k)) {
        (true, _) => Holds::Surely,
        (false, true) => Holds::Possibly,
        (false, false) => Holds::Not,
    }
}

/// What one generator makes of a dish.
#[auto_spec]
pub fn rule(g: Generator, d: &Dish) -> (v: Verdict) {
    match g {
        Generator::No(Combination::Alone(k)) => match holds(d, k) {
            Holds::Surely => Verdict::Forbidden,
            Holds::Possibly => Verdict::Uncertain,
            Holds::Not => Verdict::Allowed,
        },
        Generator::No(Combination::With(k, l)) => match (holds(d, k), holds(d, l)) {
            (Holds::Not, _) | (_, Holds::Not) => Verdict::Allowed,
            (Holds::Surely, Holds::Surely) => Verdict::Forbidden,
            _ => Verdict::Uncertain,
        },
        Generator::Sourced(k) => match holds(d, k) {
            Holds::Not => Verdict::Allowed,
            _ => Verdict::Uncertain,
        },
        Generator::Allergy(k) => match holds(d, k) {
            Holds::Not => Verdict::Allowed,
            _ => Verdict::Forbidden,
        },
    }
}

/// What a limit makes of a dish: the worst verdict of its generators.
pub open spec fn means(limit: Seq<Generator>, d: Dish) -> Verdict {
    worst(limit.map_values(|g: Generator| rule(g, &d)))
}

fn verdict(limit: &[Generator], d: &Dish) -> (v: Verdict)
    ensures
        v == means(limit@, *d),
{
    let verdicts: Vec<Verdict> = limit.iter().map(
        |g: &Generator| -> (v: Verdict)
            ensures
                v == rule(*g, d),
            { rule(*g, d) },
    ).collect();
    assert(verdicts@ == limit@.map_values(|g: Generator| rule(g, d)));
    worst_of(verdicts)
}

/// Whether `g` alone applies `h`: on every dish its verdict is no better.
#[auto_spec]
pub fn implies(g: Generator, h: Generator) -> (i: bool) {
    match (g, h) {
        (
            Generator::Allergy(k),
            Generator::Allergy(l)
            | Generator::Sourced(l)
            | Generator::No(Combination::Alone(l)),
        )
        | (Generator::Sourced(k), Generator::Sourced(l))
        | (
            Generator::No(Combination::Alone(k)),
            Generator::Sourced(l)
            | Generator::No(Combination::Alone(l)),
        ) => k == l,
        (
            Generator::Allergy(k)
            | Generator::No(Combination::Alone(k)),
            Generator::No(Combination::With(l, m)),
        ) => k == l || k == m,
        (Generator::No(Combination::With(j, k)), Generator::No(Combination::With(l, m))) => (j == l
            && k == m) || (j == m && k == l),
        _ => false,
    }
}

proof fn an_implied_generator_adds_nothing(g: Generator, h: Generator, d: Dish)
    requires
        implies(g, h),
    ensures
        meet(rule(g, &d), rule(h, &d)) == rule(g, &d),
{
}

pub open spec fn applies(a: Seq<Generator>, h: Generator) -> bool {
    exists|j: int| 0 <= j < a.len() && implies(#[trigger] a[j], h)
}

/// Every generator of `b` is implied by one of `a`.
pub open spec fn covers(a: Seq<Generator>, b: Seq<Generator>) -> bool {
    forall|i: int| 0 <= i < b.len() ==> applies(a, #[trigger] b[i])
}

/// Choosing a limit that one already chosen covers changes no verdict, so the profile may lock it.
pub proof fn a_covered_limit_adds_nothing(a: Seq<Generator>, b: Seq<Generator>, d: Dish)
    requires
        covers(a, b),
    ensures
        means(a + b, d) == means(a, d),
{
    let judged = |limit: Seq<Generator>| limit.map_values(|g: Generator| rule(g, &d));
    assert(judged(a + b) == judged(a) + judged(b));
    joining_meets(judged(a), judged(b));
    assert forall|v: Verdict| judged(b).contains(v) implies #[trigger] meet(means(a, d), v)
        == means(a, d) by {
        let h = b[judged(b).index_of(v)];
        let j = choose|j: int| 0 <= j < a.len() && implies(#[trigger] a[j], h);
        an_implied_generator_adds_nothing(a[j], h, d);
        assert(judged(a)[j] == rule(a[j], &d));
    }
}

/// Whether limit `a` already applies limit `b`.
pub fn includes(a: &[Generator], b: &[Generator]) -> (included: bool)
    ensures
        included == covers(a@, b@),
{
    b.iter().all(
        |h: &Generator| -> (i: bool)
            ensures
                i == applies(a@, *h),
            {
                a.iter().any(
                    |g: &Generator| -> (i: bool)
                        ensures
                            i == implies(*g, *h),
                        { implies(*g, *h) },
                )
            },
    )
}

/// The diets. The project wiki quotes the texts that halal and kosher follow.
#[derive(Clone, Copy)]
#[cfg_attr(
    feature = "derives",
    derive(Debug, PartialEq, Eq, PartialOrd, Ord, strum::Display),
    strum(serialize_all = "snake_case")
)]
pub enum Diet {
    Vegetarian,
    Vegan,
    Halal,
    Kosher,
}

/// What vegan forbids beyond vegetarian.
pub const VEGAN: [Generator; 3] = [
    Generator::No(Combination::Alone(Class::Dairy)),
    Generator::No(Combination::Alone(Class::Egg)),
    Generator::No(Combination::Alone(Class::Honey)),
];

/// What vegetarian forbids beyond kosher, whose rules already remove every other animal.
pub const VEGETARIAN: [Generator; 5] = [
    Generator::No(Combination::Alone(Class::RedMeat)),
    Generator::No(Combination::Alone(Class::Poultry)),
    Generator::No(Combination::Alone(Class::Fish)),
    Generator::No(Combination::Alone(Class::Gelatin)),
    Generator::No(Combination::Alone(Class::Cricket)),
];

/// The kosher rules that an ingredient list can show. Gelatin is left to the label, since its source decides.
pub const KOSHER: [Generator; 10] = [
    Generator::No(Combination::Alone(Class::Pork)),
    Generator::No(Combination::Alone(Class::Shellfish)),
    Generator::No(Combination::Alone(Class::FinlessFish)),
    Generator::No(Combination::Alone(Class::AmphibianReptile)),
    Generator::No(Combination::Alone(Class::Uncloven)),
    Generator::No(Combination::Alone(Class::Blood)),
    Generator::No(Combination::Alone(Class::Insect)),
    Generator::Sourced(Class::Gelatin),
    Generator::No(Combination::With(Class::RedMeat, Class::Dairy)),
    Generator::No(Combination::With(Class::Poultry, Class::Dairy)),
];

/// The halal rules that an ingredient list can show. Gelatin, wine vinegar and brewed soy sauce are left to the label,
/// since their source or the school decides.
pub const HALAL: [Generator; 8] = [
    Generator::No(Combination::Alone(Class::Pork)),
    Generator::No(Combination::Alone(Class::AmphibianReptile)),
    Generator::No(Combination::Alone(Class::Blood)),
    Generator::No(Combination::Alone(Class::Insect)),
    Generator::No(Combination::Alone(Class::Cricket)),
    Generator::No(Combination::Alone(Class::Alcohol)),
    Generator::Sourced(Class::AlcoholTrace),
    Generator::Sourced(Class::Gelatin),
];

/// A choice in the profile: a diet, or an allergy to one class.
#[derive(Clone, Copy)]
#[cfg_attr(
    feature = "derives",
    derive(Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize),
    serde(into = "String", try_from = "String")
)]
pub enum Choice {
    Diet(Diet),
    Allergy(Class),
}

/// The generators of a choice: for a diet, those of the diets it includes, then its own.
pub open spec fn chosen(c: Choice) -> Seq<Generator> {
    match c {
        Choice::Diet(Diet::Vegan) => KOSHER@ + VEGETARIAN@ + VEGAN@,
        Choice::Diet(Diet::Vegetarian) => KOSHER@ + VEGETARIAN@,
        Choice::Diet(Diet::Kosher) => KOSHER@,
        Choice::Diet(Diet::Halal) => HALAL@,
        Choice::Allergy(k) => seq![Generator::Allergy(k)],
    }
}

/// The generators that decide a choice, in the order of [`chosen`]. Some may repeat what an earlier one implies, which
/// changes no verdict.
pub fn generators_of(c: Choice) -> (all: Vec<Generator>)
    ensures
        all@ == chosen(c),
{
    let all = match c {
        Choice::Diet(Diet::Vegan) => joined(
            joined(joined(Vec::new(), &KOSHER), &VEGETARIAN),
            &VEGAN,
        ),
        Choice::Diet(Diet::Vegetarian) => joined(joined(Vec::new(), &KOSHER), &VEGETARIAN),
        Choice::Diet(Diet::Kosher) => joined(Vec::new(), &KOSHER),
        Choice::Diet(Diet::Halal) => joined(Vec::new(), &HALAL),
        Choice::Allergy(k) => vec![Generator::Allergy(k)],
    };
    assert(all@ == chosen(c));
    all
}

/// `limit` followed by `more`.
fn joined(limit: Vec<Generator>, more: &[Generator]) -> (all: Vec<Generator>)
    ensures
        all@ == limit@ + more@,
{
    let mut all = limit;
    all.extend_from_slice(more);
    assert(all@ == limit@ + more@);
    all
}

/// What one choice makes of the dish.
pub fn choice_verdict(c: Choice, d: &Dish) -> (v: Verdict)
    ensures
        v == means(chosen(c), *d),
{
    verdict(&generators_of(c), d)
}

/// Whether choosing `a` already applies `b`: the profile ticks and locks every choice a chosen one includes.
pub fn choice_includes(a: Choice, b: Choice) -> (included: bool)
    ensures
        included == covers(chosen(a), chosen(b)),
{
    includes(&generators_of(a), &generators_of(b))
}

/// What the person's choices together make of the dish: a forbidden dish is removed, and an uncertain one is marked
/// "check the label".
pub fn person_verdict(choices: &[Choice], d: &Dish) -> (v: Verdict)
    ensures
        v == worst(choices@.map_values(|c: Choice| means(chosen(c), *d))),
{
    let verdicts: Vec<Verdict> = choices.iter().map(
        |c: &Choice| -> (v: Verdict)
            ensures
                v == means(chosen(*c), *d),
            { choice_verdict(*c, d) },
    ).collect();
    assert(verdicts@ == choices@.map_values(|c: Choice| means(chosen(c), *d)));
    worst_of(verdicts)
}

/// Every choice forbids a dish that holds every class, which is how a dish with an unknown ingredient is given.
pub proof fn every_choice_forbids_the_unknown(c: Choice, d: Dish)
    requires
        forall|k: Class| holds(&d, k) is Surely,
    ensures
        means(chosen(c), d) is Forbidden,
{
    let judged = chosen(c).map_values(|g: Generator| rule(g, &d));
    assert(chosen(c)[0] is No || chosen(c)[0] is Allergy);
    assert(judged[0] == rule(chosen(c)[0], &d));
}

/// What a request adds to a dish: what its portion costs, and the person's history with it.
#[derive(Clone, Copy)]
#[cfg_attr(feature = "derives", derive(Debug, PartialEq, Eq))]
pub struct Candidate {
    /// Energy of the portion in whole kilocalories.
    pub kcal: u64,
    /// Whole minutes to cook; absent when the recipe gives no time.
    pub minutes: Option<u32>,
    /// The person disliked the dish, or asked for another one like it.
    pub refused: bool,
    /// The dish is of a kind eaten at the meal asked for.
    pub of_meal: bool,
    /// What the person asked to lower, in thousandths of its unit; absent when they asked for nothing lower, or when
    /// the recipe does not say.
    pub lowered: Option<u64>,
}

/// What a request asks of a candidate besides its diets and allergies. Relaxing a request leaves out its energy and
/// time rules, so a diet or an allergy is never relaxed.
#[derive(Clone, Copy)]
#[cfg_attr(feature = "derives", derive(Debug, PartialEq, Eq, strum::Display), strum(serialize_all = "snake_case"))]
pub enum Rule {
    /// At most this many kilocalories a portion.
    Energy(u64),
    /// At most this many minutes to cook.
    Time(u32),
    /// Not a dish the person disliked or asked to replace.
    Refused,
    /// Of a kind eaten at the meal asked for, so a drink is no dinner.
    Meal,
    /// Lower than the dish the person criticised, which has this much. No dish is lower than an unknown amount.
    Critique(Option<u64>),
}

/// Energy of a portion in whole kilocalories, from the energy per 100 g. It rounds up, so rounding never lets a
/// portion pass an energy limit that it exceeds.
#[allow(clippy::manual_div_ceil, reason = "Verus has no specification for `div_ceil`")]
pub fn portion_kcal(per_100_g: u32, grams: u32) -> (kcal: u64)
    ensures
        per_100_g * grams <= 100 * kcal < per_100_g * grams + 100,
{
    proof {
        vstd::arithmetic::mul::lemma_mul_upper_bound(
            per_100_g as int,
            u32::MAX as int,
            grams as int,
            u32::MAX as int,
        );
    }
    (per_100_g as u64 * grams as u64 + 99) / 100
}

/// Whether the rule permits the candidate. A recipe without a time never passes a time rule.
#[auto_spec]
pub fn permits(r: Rule, c: Candidate) -> (p: bool) {
    match r {
        Rule::Energy(most) => c.kcal <= most,
        Rule::Time(most) => match c.minutes {
            Some(needed) => needed <= most,
            None => false,
        },
        Rule::Refused => !c.refused,
        Rule::Meal => c.of_meal,
        Rule::Critique(theirs) => match (c.lowered, theirs) {
            (Some(own), Some(theirs)) => own < theirs,
            _ => false,
        },
    }
}

/// A criticised dish is never offered again as an answer to its own critique.
proof fn no_dish_answers_its_own_critique(c: Candidate)
    ensures
        !permits(Rule::Critique(c.lowered), c),
{
}

/// By how much the candidate exceeds the energy or the time left. `None` when that is unknown, or when the rule limits
/// neither.
#[auto_spec]
pub fn excess(r: Rule, c: Candidate) -> (e: Option<u64>) {
    match (r, c.minutes) {
        (Rule::Energy(most), _) => Some(c.kcal.saturating_sub(most)),
        (Rule::Time(most), Some(needed)) => Some(needed.saturating_sub(most) as u64),
        _ => None,
    }
}

proof fn a_budget_permits_what_does_not_exceed_it(r: Rule, c: Candidate)
    requires
        r is Energy || r is Time,
    ensures
        permits(r, c) <==> excess(r, c) == Some(0u64),
{
}

/// The filter: a candidate stays when the person's choices do not forbid its dish and every rule permits it. A
/// request that leaves out a rule therefore keeps at least the same candidates, and still none a choice forbids.
///
/// `judged` is the [`person_verdict`] of the candidate's dish. Many dishes hold the same classes, so a caller judges
/// each such set once for all of them.
pub fn keeps(judged: Verdict, rules: &[Rule], c: Candidate) -> (kept: bool)
    ensures
        kept == {
            &&& !(judged is Forbidden)
            &&& forall|i: int| 0 <= i < rules@.len() ==> permits(#[trigger] rules@[i], c)
        },
{
    !matches!(judged, Verdict::Forbidden) && rules.iter().all(
        |r: &Rule| -> (p: bool)
            ensures
                p == permits(*r, c),
            { permits(*r, c) },
    )
}

/// Whether relaxation may offer the candidate: its choices do not forbid it, the person has not refused it, it
/// suits the meal, and it exceeds the budget by a known amount. `judged` is the [`person_verdict`] of its dish.
pub fn relaxable(judged: Verdict, budget: &[Rule], c: Candidate) -> (offered: bool)
    ensures
        offered == {
            &&& !(judged is Forbidden)
            &&& !c.refused
            &&& c.of_meal
            &&& forall|i: int| 0 <= i < budget@.len() ==> excess(#[trigger] budget@[i], c) is Some
            &&& exists|i: int| 0 <= i < budget@.len() && !permits(#[trigger] budget@[i], c)
        },
{
    let always = [Rule::Refused, Rule::Meal];
    assert(always@[0] is Refused && always@[1] is Meal);
    keeps(judged, &always, c) && budget.iter().all(
        |r: &Rule| -> (known: bool)
            ensures
                known == (excess(*r, c) is Some),
            { excess(*r, c).is_some() },
    ) && !keeps(Verdict::Allowed, budget, c)
}

/// Which of the choices, and then which of the rules, would each remove the candidate on its own. `judged` is the
/// [`choice_verdict`] of each choice on the candidate's dish.
pub fn removers(judged: &[Verdict], rules: &[Rule], c: Candidate) -> (gone: Vec<bool>)
    ensures
        gone@ == judged@.map_values(|v: Verdict| v is Forbidden) + rules@.map_values(
            |r: Rule| !permits(r, c),
        ),
{
    let mut gone: Vec<bool> = judged.iter().map(
        |v: &Verdict| -> (g: bool)
            ensures
                g == (*v is Forbidden),
            { matches!(*v, Verdict::Forbidden) },
    ).collect();
    let mut by_rule: Vec<bool> = rules.iter().map(
        |r: &Rule| -> (g: bool)
            ensures
                g == !permits(*r, c),
            { !permits(*r, c) },
    ).collect();
    assert(gone@ == judged@.map_values(|v: Verdict| v is Forbidden));
    assert(by_rule@ == rules@.map_values(|r: Rule| !permits(r, c)));
    gone.append(&mut by_rule);
    gone
}

/// The place of the only remover, when there is exactly one.
pub fn only(gone: &[bool]) -> (place: Option<usize>)
    ensures
        match place {
            Some(place) => place < gone@.len() && forall|i: int|
                0 <= i < gone@.len() ==> #[trigger] gone@[i] == (i == place),
            None => forall|i: int|
                0 <= i < gone@.len() && #[trigger] gone@[i] ==> exists|j: int|
                    0 <= j < gone@.len() && j != i && #[trigger] gone@[j],
        },
{
    let is_gone = |g: &bool| -> (r: bool)
        ensures
            r == *g,
        { *g };
    let place = gone.iter().position(is_gone)?;
    let later = &gone[place + 1..];
    assert forall|i: int| place < i < gone@.len() implies #[trigger] gone@[i] == later@[i - place
        - 1] by {}
    assert forall|i: int| 0 <= i < later@.len() implies #[trigger] later@[i] == gone@[place + 1
        + i] by {}
    if later.iter().any(is_gone) {
        None
    } else {
        Some(place)
    }
}

/// A candidate stays exactly when nothing removes it.
proof fn what_nobody_removes_stays(judged: Seq<Verdict>, rules: Seq<Rule>, c: Candidate)
    ensures
        ({
            let gone = judged.map_values(|v: Verdict| v is Forbidden) + rules.map_values(
                |r: Rule| !permits(r, c),
            );
            !gone.contains(true) <==> {
                &&& !(worst(judged) is Forbidden)
                &&& forall|i: int| 0 <= i < rules.len() ==> permits(#[trigger] rules[i], c)
            }
        }),
{
    let by_choice = judged.map_values(|v: Verdict| v is Forbidden);
    let by_rule = rules.map_values(|r: Rule| !permits(r, c));
    let gone = by_choice + by_rule;
    if judged.contains(Verdict::Forbidden) {
        assert(gone[judged.index_of(Verdict::Forbidden)]);
    }
    if exists|i: int| 0 <= i < rules.len() && !permits(#[trigger] rules[i], c) {
        let i = choose|i: int| 0 <= i < rules.len() && !permits(#[trigger] rules[i], c);
        assert(gone[judged.len() + i]);
    }
    if gone.contains(true) {
        let i = gone.index_of(true);
        if i < judged.len() {
            assert(judged[i] is Forbidden);
        } else {
            assert(by_rule[i - judged.len()]);
        }
    }
}

/// A choice that another includes removes nothing on its own: the other one removes the dish as well.
pub proof fn an_included_choice_never_removes_alone(outer: Choice, inner: Choice, d: Dish)
    requires
        covers(chosen(outer), chosen(inner)),
        means(chosen(inner), d) is Forbidden,
    ensures
        means(chosen(outer), d) is Forbidden,
{
    let judged = |limit: Seq<Generator>| limit.map_values(|g: Generator| rule(g, &d));
    a_covered_limit_adds_nothing(chosen(outer), chosen(inner), d);
    joining_meets(judged(chosen(outer)), judged(chosen(inner)));
    assert(judged(chosen(outer) + chosen(inner)) == judged(chosen(outer)) + judged(chosen(inner)));
}

/// Whoever chooses more is allowed no more: a staple that the longer list leaves at home, the shorter one leaves too.
pub proof fn choosing_more_allows_no_more(fewer: Seq<Choice>, more: Seq<Choice>, d: Dish)
    requires
        forall|c: Choice| fewer.contains(c) ==> more.contains(c),
        worst(more.map_values(|c: Choice| means(chosen(c), d))) is Allowed,
    ensures
        worst(fewer.map_values(|c: Choice| means(chosen(c), d))) is Allowed,
{
    let judged = |choices: Seq<Choice>| choices.map_values(|c: Choice| means(chosen(c), d));
    assert forall|v: Verdict| #[trigger] judged(fewer).contains(v) implies judged(more).contains(
        v,
    ) by {
        let c = fewer[judged(fewer).index_of(v)];
        assert(fewer.contains(c) && more.contains(c));
        assert(judged(more)[more.index_of(c)] == means(chosen(c), d));
    }
}

} // verus!
