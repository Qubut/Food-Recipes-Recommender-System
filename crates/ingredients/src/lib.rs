//! What the texts of a recipe hold, read from the knowledge tables.
//!
//! The tables say which food classes each folded ingredient phrase contains or possibly contains, and which phrases
//! are known at all. [`Knowledge`] turns the texts of a recipe into the dish the filter judges. A phrase nobody knows
//! makes the whole dish unknown, so a gap in the tables hides a dish instead of breaking a diet.

pub mod fold;

use aho_corasick::{AhoCorasick, MatchKind};
use filtering::{Class, Dish};
use indexmap::IndexMap;
use itertools::Itertools;
use serde::Deserialize;

pub use aho_corasick::BuildError;
pub use fold::{fold, folded};

/// The status of a class every typical product of a phrase shows, or that the ontology asserts.
pub const CONTAINED: &str = "contained";

/// The status of a class that some products of a phrase show, so only the label can tell.
pub const POSSIBLE: &str = "possible";

/// One row of the knowledge tables: a folded phrase holds a class.
#[derive(Debug, Clone, Deserialize)]
pub struct Fact {
    pub phrase: String,
    pub class: Class,
    pub status: Status,
}

/// How surely the phrase of a [`Fact`] holds its class: [`CONTAINED`] or [`POSSIBLE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Contained,
    Possible,
}

/// The texts of one recipe, folded.
#[derive(Debug, Clone, Default)]
pub struct Words {
    lines: Vec<String>,
    /// The running text around the ingredient list: name and directions.
    text: String,
}

impl Words {
    /// Brings the ingredient lines and the running text into the spelling of the tables. They stay apart, because a
    /// food that only the running text mentions is not surely in the dish. No phrase reaches over a punctuation mark or
    /// a line end: "Cook the rice. Mix well." mentions no rice mix.
    pub fn new<'a>(ingredients: impl IntoIterator<Item = &'a String>, text: &str) -> Self {
        let ends = ['\n', '.', ',', ';', ':', '!', '?', '(', ')'];
        Self {
            lines: ingredients.into_iter().map(|line| folded(line)).collect(),
            text: text.split(ends).map(folded).join(" | "),
        }
    }

    /// These texts with one folded phrase replaced by another wherever it stands as whole words.
    /// `None` when no ingredient line names the phrase, since there is then nothing to replace.
    pub fn swapped(&self, from: &str, to: &str) -> Option<Self> {
        let (from, to) = (pad(from), pad(to));
        let swap = |text: &String| pad(text).replace(&from, &to).split_whitespace().join(" ");
        self.lines
            .iter()
            .any(|line| pad(line).contains(&from))
            .then(|| Self {
                lines: self.lines.iter().map(swap).collect(),
                text: swap(&self.text),
            })
    }
}

/// `text` with every word between two spaces of its own, so that a padded phrase is found only as
/// whole words and two neighbouring phrases are both found.
fn pad(text: &str) -> String {
    format!(" {} ", text.replace(' ', "  "))
}

/// A phrase of the knowledge tables.
#[derive(Debug, Clone, Default)]
struct Food {
    /// Whether the tables claim to know every class it holds. "Bacon bit" is only known to hold
    /// pork, so a recipe that lists it stays unknown.
    known: bool,
    holds: Dish,
}

/// Every phrase of the knowledge tables, with the classes it holds.
#[derive(Debug, Clone)]
pub struct Knowledge {
    phrases: IndexMap<String, Food>,
    /// Finds the phrases in running text, the longest first, so that "peanut butter" is not read
    /// as "butter". A pattern's number is the phrase's place in `phrases`.
    finder: AhoCorasick,
}

impl Knowledge {
    /// `known` lists the phrases whose facts are complete; one without a fact holds nothing.
    pub fn new(
        known: impl IntoIterator<Item = String>,
        facts: impl IntoIterator<Item = Fact>,
    ) -> Result<Self, BuildError> {
        let mut phrases: IndexMap<String, Food> = known
            .into_iter()
            .map(|phrase| {
                let food = Food {
                    known: true,
                    ..Food::default()
                };
                (phrase, food)
            })
            .collect();
        facts.into_iter().for_each(|fact| {
            let holds = &mut phrases.entry(fact.phrase).or_default().holds;
            match fact.status {
                Status::Contained => holds.contained.push(fact.class),
                Status::Possible => holds.possible.push(fact.class),
            }
        });
        let finder = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(phrases.keys().map(|phrase| pad(phrase)))?;
        Ok(Self { phrases, finder })
    }

    /// What a recipe holds: the classes of its ingredient lines, and possibly every class of a
    /// food that only its running text mentions.
    ///
    /// A recipe that says "stir in the peanuts" without listing them possibly holds peanut, so an
    /// allergy removes it and a diet marks it. A recipe without ingredients, or with a line the
    /// tables do not know, is unknown, which every choice forbids.
    pub fn held(&self, words: &Words) -> Dish {
        let listed: Option<Vec<&Dish>> = words
            .lines
            .iter()
            .map(|line| {
                self.phrases
                    .get(line)
                    .filter(|food| food.known)
                    .map(|food| &food.holds)
            })
            .collect();
        let Some(listed) = listed.filter(|listed| !listed.is_empty()) else {
            return Dish::unknown();
        };
        let text = pad(&words.text);
        let mentioned = self
            .finder
            .find_iter(&text)
            .map(|found| &self.phrases[found.pattern().as_usize()].holds)
            .flat_map(|food| food.contained.iter().chain(&food.possible));
        Dish {
            contained: distinct(listed.iter().flat_map(|line| &line.contained)),
            possible: distinct(
                listed
                    .iter()
                    .flat_map(|line| &line.possible)
                    .chain(mentioned),
            ),
        }
    }
}

fn distinct<'a>(classes: impl Iterator<Item = &'a Class>) -> Vec<Class> {
    classes.copied().sorted_unstable().dedup().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(line: &str, text: &str) -> Dish {
        let fact = |phrase: &str, class| Fact {
            phrase: folded(phrase),
            class,
            status: Status::Contained,
        };
        let knowledge = Knowledge::new(
            ["rice", "peanut butter", "butter"].map(folded),
            [
                fact("peanut butter", Class::Peanut),
                fact("butter", Class::Dairy),
                fact("bacon bits", Class::Pork),
            ],
        )
        .expect("the phrases build");
        knowledge.held(&Words::new([&line.to_owned()], text))
    }

    #[test]
    fn a_line_whose_facts_are_incomplete_leaves_the_recipe_unknown() {
        assert_eq!(held("bacon bits", ""), Dish::unknown());
        assert_eq!(held("moon dust", ""), Dish::unknown());
        assert_eq!(held("rice", ""), Dish::default());
    }

    #[test]
    fn a_food_only_the_text_mentions_is_possible_and_the_longest_phrase_wins() {
        let mentions = |text| held("rice", text).possible;
        assert_eq!(mentions("Stir in the peanut butter."), [Class::Peanut]);
        assert_eq!(mentions("Top with bacon bits."), [Class::Pork]);
        assert_eq!(mentions("Butterfly the shrimp-free roll."), []);
        assert_eq!(mentions("Chop the peanut. Butter nothing."), [Class::Dairy]);
    }
}
