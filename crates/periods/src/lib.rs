//! The time split of the evaluation: a method learns from the earlier ratings and is judged on the later ones.
//!
//! Everybody's ratings share the same two cuts. Cutting each person's history on its own would let a method learn from
//! ratings that other people gave after the moment it is asked about.
use vstd::contrib::auto_spec;
use vstd::prelude::*;

verus! {

/// The three periods, in the order of their days.
#[derive(Clone, Copy, PartialEq, Eq, Debug, StructuralEq)]
pub enum Period {
    Train,
    Validation,
    Test,
}

/// The period of a day, given the first day of validation and the first day of the test.
#[auto_spec]
pub fn period(day: i32, validation_from: i32, test_from: i32) -> (p: Period) {
    if day >= test_from {
        Period::Test
    } else if day >= validation_from {
        Period::Validation
    } else {
        Period::Train
    }
}

/// Each cut is the first day of the period it opens.
proof fn each_cut_opens_its_period(validation_from: i32, test_from: i32)
    requires
        validation_from < test_from,
    ensures
        period(validation_from, validation_from, test_from) is Validation,
        period(test_from, validation_from, test_from) is Test,
{
}

/// Every day a method learns from lies before every day it is judged on, whether it is tuned on the validation period or
/// tested after learning from both earlier ones.
proof fn nothing_learned_is_as_late_as_what_is_judged(
    learned: i32,
    judged: i32,
    validation_from: i32,
    test_from: i32,
)
    ensures
        period(learned, validation_from, test_from) is Train && !(period(
            judged,
            validation_from,
            test_from,
        ) is Train) && validation_from <= test_from ==> learned < judged,
        !(period(learned, validation_from, test_from) is Test) && period(
            judged,
            validation_from,
            test_from,
        ) is Test ==> learned < judged,
{
}

} // verus!
