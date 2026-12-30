//! The ordering stage of the recommender: the list picked from the scored pool for variety.
//!
//! A round ranks the dishes still to pick, and its head is the pick. [`next`] makes the following round from the rest,
//! and [`rounds`] repeats it until the list is long enough. The list is the heads of the rounds, so it holds only dishes
//! of the pool, each once, and every pick is the best of its round.
use vstd::contrib::auto_spec;
use vstd::prelude::*;
#[cfg(verus_only)]
use vstd::{relations::sorted_by, std_specs::slice::cmp_le};

verus! {

broadcast use {
    vstd::laws_cmp::group_laws_cmp,
    vstd::seq_lib::to_multiset_contains,
    vstd::seq_lib::to_multiset_len,
    vstd::std_specs::iter::map_postcondition,
};

/// A dish to pick: the points it misses in this round, its number in the pool, and the points its score misses. The
/// dish that misses least comes first, and among equals the lower number.
pub type Dish = (u64, u32, u64);

/// A dish after a pick: it misses its own points and the penalty for resembling that pick, or what an earlier pick
/// already costs it when that is more. So the pick it resembles most counts, and only that one.
#[auto_spec]
pub fn penalised(dish: Dish, penalty: u64) -> (d: Dish) {
    let more = dish.2.saturating_add(penalty).saturating_sub(dish.0);
    (dish.0.saturating_add(more), dish.1, dish.2)
}

proof fn the_closest_pick_counts(dish: Dish, penalty: u64)
    ensures
        penalised(dish, penalty).0 == vstd::math::max(
            dish.0 as int,
            dish.2.saturating_add(penalty) as int,
        ),
{
}

/// The round is ranked: no dish misses fewer points than one before it.
pub open spec fn ranked(round: Seq<Dish>) -> bool {
    sorted_by(round, |a: Dish, b: Dish| cmp_le(a, b))
}

/// The numbers of a round's dishes, in its order.
pub open spec fn numbers(round: Seq<Dish>) -> Seq<u32> {
    round.map_values(|dish: Dish| dish.1)
}

/// What the dishes a round leaves miss after its pick.
pub open spec fn left(round: Seq<Dish>, penalties: Seq<u64>) -> Seq<Dish> {
    round[1..].map_values(|dish: Dish| penalised(dish, penalties[dish.1 as int]))
}

/// The round after `round`: the dishes its pick leaves, each with its penalty by number, best first.
pub fn next(round: &[Dish], penalties: &[u64]) -> (following: Vec<Dish>)
    requires
        round@.len() > 0,
        forall|i: int| 0 <= i < round@.len() ==> (#[trigger] round@[i]).1 < penalties@.len(),
    ensures
        ranked(following@),
        following@.len() == round@.len() - 1,
        following@.to_multiset() == left(round@, penalties@).to_multiset(),
{
    let mut following: Vec<Dish> = round[1..].iter().map(
        |dish: &Dish| -> (p: Dish)
            requires
                dish.1 < penalties@.len(),
            ensures
                p == penalised(*dish, penalties@[dish.1 as int]),
            { penalised(*dish, penalties[dish.1 as usize]) },
    ).collect();
    assert(following@ == left(round@, penalties@));
    following.sort();
    following
}

/// Reordering dishes with different numbers keeps the numbers, each once.
proof fn reordering_keeps_the_numbers(a: Seq<Dish>, b: Seq<Dish>)
    requires
        a.to_multiset() == b.to_multiset(),
        numbers(b).no_duplicates(),
    ensures
        numbers(a).no_duplicates(),
        forall|n: u32| #[trigger] numbers(a).contains(n) ==> numbers(b).contains(n),
{
    assert forall|i: int, j: int| 0 <= i < b.len() && 0 <= j < b.len() && i != j implies b[i]
        != b[j] by {
        assert(numbers(b)[i] != numbers(b)[j]);
    }
    b.lemma_multiset_has_no_duplicates();
    a.lemma_multiset_has_no_duplicates_conv();
    let place = |dish: Dish| b.index_of(dish);
    assert forall|i: int| 0 <= i < a.len() implies 0 <= #[trigger] place(a[i]) < b.len() && b[place(
        a[i],
    )] == a[i] by {
        assert(a.contains(a[i]));
        assert(a.to_multiset().count(a[i]) > 0);
    }
    assert forall|i: int, j: int| 0 <= i < a.len() && 0 <= j < a.len() && i != j implies numbers(
        a,
    )[i] != numbers(a)[j] by {
        assert(numbers(b)[place(a[i])] == a[i].1);
        assert(numbers(b)[place(a[j])] == a[j].1);
    }
    assert forall|n: u32| #[trigger] numbers(a).contains(n) implies numbers(b).contains(n) by {
        let i = numbers(a).index_of(n);
        assert(numbers(b)[place(a[i])] == n);
    }
}

/// The dishes the rounds pick, by number and in the order they are picked.
pub open spec fn picks(rounds: Seq<Vec<Dish>>) -> Seq<u32> {
    rounds.map_values(|round: Vec<Dish>| round[0].1)
}

/// The rounds that pick a list of `most` dishes from `first`, or of all of them when there are fewer. `penalties` gives
/// what resembling the dish of a number costs every dish of the pool; it is asked once for each pick but the last.
pub fn rounds<E, F: Fn(u32) -> Result<Vec<u64>, E>>(
    first: Vec<Dish>,
    most: usize,
    penalties: &F,
) -> (all: Result<Vec<Vec<Dish>>, E>)
    requires
        ranked(first@),
        numbers(first@).no_duplicates(),
        forall|i: int|
            0 <= i < first@.len() ==> call_requires(penalties, ((#[trigger] first@[i]).1,)),
        forall|n: u32, costs: Vec<u64>, i: int| #[trigger]
            call_ensures(penalties, (n,), Ok(costs)) && 0 <= i < first@.len() ==> (
            #[trigger] first@[i]).1 < costs@.len(),
    ensures
        all matches Ok(all) ==> {
            &&& all@.len() == vstd::math::min(most as int, first@.len() as int)
            &&& picks(all@).no_duplicates()
            &&& forall|n: u32| #[trigger] picks(all@).contains(n) ==> numbers(first@).contains(n)
            &&& forall|i: int|
                0 <= i < all@.len() ==> (#[trigger] all@[i])@.len() > 0 && ranked(all@[i]@)
        },
    decreases most,
{
    if most == 0 || first.is_empty() {
        return Ok(Vec::new());
    }
    let pick = first[0].1;
    let mut later = if most == 1 || first.len() == 1 {
        Vec::new()
    } else {
        let costs = penalties(pick)?;
        let following = next(&first, &costs);
        proof {
            let rest = left(first@, costs@);
            assert(numbers(rest) == numbers(first@)[1..]);
            reordering_keeps_the_numbers(following@, rest);
            assert forall|n: u32| #[trigger] numbers(following@).contains(n) implies n != pick
                && numbers(first@).contains(n) by {
                let i = numbers(rest).index_of(n);
                assert(numbers(first@)[i + 1] == n && numbers(first@)[0] == pick);
            }
            assert forall|i: int| 0 <= i < following@.len() implies numbers(first@).contains(
                (#[trigger] following@[i]).1,
            ) by {
                assert(numbers(following@)[i] == following@[i].1);
                assert(numbers(following@).contains(following@[i].1));
            }
        }
        rounds(following, most - 1, penalties)?
    };
    let ghost rest = later@;
    let mut all = vec![first];
    all.append(&mut later);
    proof {
        assert(forall|i: int| 0 < i < all@.len() ==> #[trigger] all@[i] == rest[i - 1]);
        assert(picks(all@) == seq![pick] + picks(rest));
        assert(numbers(first@)[0] == pick);
        assert forall|n: u32| #[trigger] picks(all@).contains(n) implies numbers(first@).contains(
            n,
        ) by {
            let i = picks(all@).index_of(n);
            assert(i > 0 ==> picks(rest)[i - 1] == n && picks(rest).contains(n));
        }
        assert forall|i: int| 0 <= i < rest.len() implies #[trigger] picks(rest)[i] != pick by {
            assert(picks(rest).contains(picks(rest)[i]));
        }
    }
    Ok(all)
}

} // verus!
