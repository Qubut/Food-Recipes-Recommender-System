//! The diets and allergies as the profile page shows them. What each one forbids comes from the
//! filtering crate.

use std::collections::BTreeMap;

use filtering::{Choice, Combination, Generator, choice_includes};

use crate::api::LimitView;

/// Every choice with what it forbids, what it leaves to the label, the choices it includes and is
/// included in, and the sentences of `unchecked`, which say what an ingredient list cannot show.
pub fn views(unchecked: &BTreeMap<Choice, Vec<String>>) -> Vec<LimitView> {
    fn names<T: ToString>(all: impl Iterator<Item = T>) -> Vec<String> {
        all.map(|one| one.to_string()).collect()
    }
    let view = |choice: Choice| {
        let shown = choice.shown();
        let others = || Choice::ALL.into_iter().filter(|other| *other != choice);
        LimitView {
            name: choice.to_string(),
            forbidden: names(shown.iter().filter_map(|generator| match generator {
                Generator::No(Combination::Alone(class)) | Generator::Allergy(class) => Some(class),
                _ => None,
            })),
            forbidden_together: shown
                .iter()
                .filter_map(|generator| match generator {
                    Generator::No(Combination::With(one, other)) => {
                        Some(names([one, other].into_iter()))
                    }
                    _ => None,
                })
                .collect(),
            by_source: names(shown.iter().filter_map(|generator| match generator {
                Generator::Sourced(class) => Some(class),
                _ => None,
            })),
            contains: names(others().filter(|other| choice_includes(choice, *other))),
            contained_in: names(others().filter(|other| choice_includes(*other, choice))),
            unchecked: unchecked.get(&choice).cloned().unwrap_or_default(),
        }
    };
    Choice::ALL.into_iter().map(view).collect()
}
