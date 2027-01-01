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

/// The status of a class that products sold under exactly this name show. It counts for an ingredient
/// and not for the same word in the directions, which can mean something else.
pub const SOLD: &str = "sold";

/// One row of the knowledge tables: a folded phrase holds a class.
#[derive(Debug, Clone, Deserialize)]
pub struct Fact {
    pub phrase: String,
    pub class: Class,
    pub status: Status,
}

/// How surely the phrase of a [`Fact`] holds its class: [`CONTAINED`], [`POSSIBLE`] or [`SOLD`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Contained,
    Possible,
    Sold,
}

/// The texts of one recipe, folded.
#[derive(Debug, Clone, Default)]
pub struct Words {
    lines: Vec<String>,
    name: String,
    directions: String,
}

impl Words {
    /// Brings the texts into the spelling of the tables. They stay apart, because a food that only the name or the
    /// directions mention is not surely in the dish. No phrase reaches over a punctuation mark or a line end: "Cook
    /// the rice. Mix well." mentions no rice mix.
    pub fn new<'a>(
        ingredients: impl IntoIterator<Item = &'a String>,
        name: &str,
        directions: &str,
    ) -> Self {
        let ends = ['\n', '.', ',', ';', ':', '!', '?', '(', ')'];
        let text = |text: &str| text.split(ends).map(folded).join(" | ");
        Self {
            lines: ingredients.into_iter().map(|line| folded(line)).collect(),
            name: text(name),
            directions: text(directions),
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
                name: swap(&self.name),
                directions: swap(&self.directions),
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
    /// What it possibly holds on top of that as an ingredient.
    sold: Vec<Class>,
}

impl Food {
    /// What a mention of it may bring into a dish.
    fn any(&self) -> impl Iterator<Item = &Class> {
        self.holds.contained.iter().chain(&self.holds.possible)
    }
}

fn add(foods: &mut IndexMap<String, Food>, fact: Fact) {
    let food = foods.entry(fact.phrase).or_default();
    let classes = match fact.status {
        Status::Contained => &mut food.holds.contained,
        Status::Possible => &mut food.holds.possible,
        Status::Sold => &mut food.sold,
    };
    classes.push(fact.class);
}

/// What is known of each of many folded phrases, and how to find them in running text.
#[derive(Debug, Clone)]
struct Phrases<T> {
    known: IndexMap<String, T>,
    /// A pattern's number is the phrase's place in `known`.
    finder: AhoCorasick,
}

impl<T> Phrases<T> {
    fn new(known: IndexMap<String, T>) -> Result<Self, BuildError> {
        let finder = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(known.keys().map(|phrase| pad(phrase)))?;
        Ok(Self { known, finder })
    }

    /// What is known of each phrase in `text`. The longest phrase wins, so that "peanut butter" is
    /// not read as "butter".
    fn within(&self, text: &str) -> Vec<&T> {
        let text = pad(text);
        let found = self.finder.find_iter(&text);
        let known = found.map(|found| &self.known[found.pattern().as_usize()]);
        known.collect()
    }
}

/// Every phrase of the knowledge tables, with the classes it holds.
#[derive(Debug, Clone)]
pub struct Knowledge {
    foods: Phrases<Food>,
    /// Claims such as "gluten free", with the classes a dish named so is free of.
    claims: Phrases<Vec<Class>>,
}

impl Knowledge {
    /// `known` lists the phrases whose facts are complete; one without a fact holds nothing.
    /// `claims` are the words by which the name of a dish says what it is free of.
    pub fn new(
        known: impl IntoIterator<Item = String>,
        facts: impl IntoIterator<Item = Fact>,
        claims: impl IntoIterator<Item = (String, Vec<Class>)>,
    ) -> Result<Self, BuildError> {
        let mut foods: IndexMap<String, Food> = known
            .into_iter()
            .map(|phrase| {
                let food = Food {
                    known: true,
                    ..Food::default()
                };
                (phrase, food)
            })
            .collect();
        facts.into_iter().for_each(|fact| add(&mut foods, fact));
        let claims = claims.into_iter();
        let claims = claims.map(|(words, classes)| (folded(&words), classes));
        Ok(Self {
            foods: Phrases::new(foods)?,
            claims: Phrases::new(claims.collect())?,
        })
    }

    /// Adds facts from a source that knows less than the tables. A phrase of the tables takes only
    /// what is [`SOLD`] under its name. Any other phrase keeps what the tables find inside it, so
    /// that "chicken noodle soup" still possibly holds the egg of its noodles.
    pub fn extended(self, facts: impl IntoIterator<Item = Fact>) -> Result<Self, BuildError> {
        let told = |fact: &Fact| self.foods.known.contains_key(&fact.phrase);
        let (told, new): (Vec<_>, Vec<_>) = facts.into_iter().partition(told);
        let inside = new.iter().map(|fact| {
            let inside = self.foods.within(&fact.phrase).into_iter();
            let holds = Dish {
                possible: distinct(inside.flat_map(Food::any)),
                ..Dish::default()
            };
            let food = Food {
                holds,
                ..Food::default()
            };
            (fact.phrase.clone(), food)
        });
        let mut foods = self.foods.known.clone();
        foods.extend(inside);
        let sold = told.into_iter().filter(|fact| fact.status == Status::Sold);
        sold.chain(new).for_each(|fact| add(&mut foods, fact));
        Ok(Self {
            foods: Phrases::new(foods)?,
            claims: self.claims,
        })
    }

    /// What a recipe holds: the classes of its ingredient lines, and possibly every class of a
    /// food that only its name or its directions mention.
    ///
    /// A recipe that says "stir in the peanuts" without listing them possibly holds peanut, so an
    /// allergy removes it and a diet marks it. A dish named "gluten-free bread" possibly holds no
    /// gluten through the word bread, but an ingredient line that holds gluten still counts. A
    /// recipe without ingredients, or with a line the tables do not know, is unknown, which every
    /// choice forbids.
    pub fn held(&self, words: &Words) -> Dish {
        let known = |line| self.foods.known.get(line).filter(|food| food.known);
        let listed: Option<Vec<&Food>> = words.lines.iter().map(known).collect();
        let Some(listed) = listed.filter(|listed| !listed.is_empty()) else {
            return Dish::unknown();
        };
        let free = self.claims.within(&words.name).into_iter().flatten();
        let free = free.collect_vec();
        let mentioned = [&words.name, &words.directions]
            .into_iter()
            .flat_map(|text| self.foods.within(text))
            .flat_map(Food::any)
            .filter(|class| !free.contains(class));
        let possible = listed
            .iter()
            .flat_map(|food| food.holds.possible.iter().chain(&food.sold));
        Dish {
            contained: distinct(listed.iter().flat_map(|food| &food.holds.contained)),
            possible: distinct(possible.chain(mentioned)),
        }
    }
}

fn distinct<'a>(classes: impl Iterator<Item = &'a Class>) -> Vec<Class> {
    classes.copied().sorted_unstable().dedup().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(line: &str, name: &str, directions: &str) -> Dish {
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
            [
                ("dairy free".to_owned(), vec![Class::Dairy]),
                ("dairy free optional".to_owned(), vec![]),
            ],
        )
        .expect("the phrases build");
        knowledge.held(&Words::new([&line.to_owned()], name, directions))
    }

    #[test]
    fn a_line_whose_facts_are_incomplete_leaves_the_recipe_unknown() {
        assert_eq!(held("bacon bits", "", ""), Dish::unknown());
        assert_eq!(held("moon dust", "", ""), Dish::unknown());
        assert_eq!(held("rice", "", ""), Dish::default());
    }

    #[test]
    fn a_lesser_source_adds_to_the_tables_and_hides_nothing_they_find() {
        let fact = |phrase: &str, class, status| Fact {
            phrase: folded(phrase),
            class,
            status,
        };
        let tables = ["chili", "noodle", "rice"].map(folded);
        let egg = fact("noodle", Class::Egg, Status::Possible);
        let knowledge = Knowledge::new(tables, [egg], []).expect("the phrases build");
        let knowledge = knowledge.extended([
            fact("chili", Class::RedMeat, Status::Sold),
            fact("rice", Class::Gluten, Status::Possible),
            fact("noodle soup", Class::Soy, Status::Possible),
        ]);
        let knowledge = knowledge.expect("the phrases build");
        let possible = |line: &str, text| {
            let words = Words::new([&line.to_owned()], "", text);
            knowledge.held(&words).possible
        };
        assert_eq!(possible("chili", ""), [Class::RedMeat]);
        assert_eq!(possible("rice", "Stir in the chili."), []);
        assert_eq!(
            possible("rice", "Add noodle soup."),
            [Class::Egg, Class::Soy]
        );
    }

    #[test]
    fn a_food_only_the_text_mentions_is_possible_and_the_longest_phrase_wins() {
        let mentions = |text| held("rice", "", text).possible;
        assert_eq!(mentions("Stir in the peanut butter."), [Class::Peanut]);
        assert_eq!(mentions("Top with bacon bits."), [Class::Pork]);
        assert_eq!(mentions("Butterfly the shrimp-free roll."), []);
        assert_eq!(mentions("Chop the peanut. Butter nothing."), [Class::Dairy]);
        assert_eq!(held("rice", "Butter rice", "").possible, [Class::Dairy]);
    }

    #[test]
    fn a_name_that_says_free_of_a_food_outweighs_a_mention_but_never_an_ingredient() {
        let melt = "Melt the butter.";
        assert_eq!(held("rice", "Rice (Dairy-Free)", melt), Dish::default());
        assert_eq!(
            held("butter", "Dairy-Free Rice", melt).contained,
            [Class::Dairy]
        );
        assert_eq!(
            held("rice", "Dairy-Free Rice", "Add bacon bits.").possible,
            [Class::Pork]
        );
        assert_eq!(
            held("rice", "Rice (Dairy-Free Optional)", melt).possible,
            [Class::Dairy]
        );
        assert_eq!(
            held("rice", "Rice", "Dairy free. Add butter.").possible,
            [Class::Dairy]
        );
    }
}
