//! The words the knowledge tables, the profile and the API use for choices, and what a choice is made of as the
//! profile shows it. None of this decides a dish; [`crate::person_verdict`] does.

use core::fmt::{self, Display, Formatter};

use strum::VariantArray;

use crate::{
    Choice, Class, Combination, Diet, Dish, Generator, Verdict, generators_of, implies, rule,
};

impl Choice {
    /// The choices the profile offers, in the order of their names: the four diets, and an allergy for each allergen
    /// the tables find.
    pub const ALL: [Self; 13] = [
        Self::Diet(Diet::Halal),
        Self::Diet(Diet::Kosher),
        Self::Allergy(Class::Dairy),
        Self::Allergy(Class::Egg),
        Self::Allergy(Class::Fish),
        Self::Allergy(Class::Gluten),
        Self::Allergy(Class::Peanut),
        Self::Allergy(Class::Sesame),
        Self::Allergy(Class::Shellfish),
        Self::Allergy(Class::Soy),
        Self::Allergy(Class::TreeNut),
        Self::Diet(Diet::Vegan),
        Self::Diet(Diet::Vegetarian),
    ];

    /// The generators the choice brings, each once and none that another already implies: vegetarian shows "no red
    /// meat", not also "no red meat with dairy".
    pub fn shown(self) -> Vec<Generator> {
        let all = generators_of(self);
        let mut minimal: Vec<Generator> = all
            .iter()
            .copied()
            .filter(|generator| {
                !all.iter()
                    .any(|other| other != generator && implies(*other, *generator))
            })
            .collect();
        minimal.sort_unstable();
        minimal.dedup();
        minimal
    }
}

impl Display for Choice {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Diet(diet) => write!(formatter, "{diet}"),
            Self::Allergy(class) => write!(formatter, "no_{class}"),
        }
    }
}

impl From<Choice> for String {
    fn from(choice: Choice) -> Self {
        choice.to_string()
    }
}

/// Reads a choice by its name, such as `vegan` or `no_dairy`. A name nobody can choose is refused with a sentence
/// that can be shown.
impl TryFrom<String> for Choice {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|choice| choice.to_string() == name)
            .ok_or_else(|| format!("there is no limit named {name}"))
    }
}

impl Dish {
    /// The classes the person is told to check on the label: those of every generator of `choices` that can neither
    /// forbid nor clear this dish from its ingredient list.
    pub fn check_label(&self, choices: &[Choice]) -> Vec<Class> {
        let mut classes: Vec<Class> = choices
            .iter()
            .flat_map(|choice| generators_of(*choice))
            .filter(|generator| rule(*generator, self) == Verdict::Uncertain)
            .flat_map(|generator| match generator {
                Generator::No(Combination::Alone(class))
                | Generator::Sourced(class)
                | Generator::Allergy(class) => {
                    vec![class]
                }
                Generator::No(Combination::With(one, other)) => vec![one, other],
            })
            .collect();
        classes.sort_unstable();
        classes.dedup();
        classes
    }

    /// A dish with a word the knowledge tables do not know: it is given as holding every class, so every choice
    /// forbids it.
    pub fn unknown() -> Self {
        Self {
            contained: Class::VARIANTS.to_vec(),
            possible: Vec::new(),
        }
    }
}
