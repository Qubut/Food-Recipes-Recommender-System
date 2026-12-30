//! One-sentence reasons for the dishes of an answer. Each sentence comes from the stage
//! that ordered the dish and states only what was computed for this request, so a reason
//! never names a rating the person did not give.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use itertools::{Itertools, izip};

use crate::api::{Dish, Serving, Stock, TasteSource};
use crate::catalogue::UnknownDish;
use crate::domain::{Change, Critique, Verdict};
use crate::pipeline::measured;
use crate::relaxation::Excess;
use crate::{Assistant, Served};

/// Reasons for one request.
pub(super) struct Explainer<'a> {
    assistant: &'a Assistant,
    served: &'a Served<'a>,
    /// Dishes the person liked, each once.
    liked: Vec<u32>,
    /// The list without the rating of a dish, kept so that each rating is left out at most once.
    without: HashMap<u32, Vec<u32>>,
}

impl<'a> Explainer<'a> {
    pub(super) fn new(assistant: &'a Assistant, served: &'a Served<'a>) -> Self {
        let verdicts = served.request.verdicts.iter();
        Self {
            assistant,
            served,
            liked: verdicts.filter_map(Verdict::liked).unique().collect(),
            without: HashMap::new(),
        }
    }

    /// The reason for `dish`, which the ranking picked. Food that spoils soon comes first, because
    /// it decides what to cook before any taste does.
    pub(super) fn reason(&mut self, dish: &Dish) -> Result<String, UnknownDish> {
        let soon = self.uses_up(dish);
        let reason = match self.again(dish) {
            Some(sentence) => Some(sentence),
            None => self.of_taste(dish)?,
        };
        let fallback = || soon.is_none().then(|| self.functional(dish));
        let reason = reason.or_else(fallback);
        Ok(soon.iter().chain(&reason).join(" "))
    }

    /// The foods the dish uses that spoil within `explain_soon` days, soonest first.
    fn uses_up(&self, dish: &Dish) -> Option<String> {
        let within = 0..=self.assistant.config.explain_soon;
        let left = |stock: &Stock| stock.days_left.filter(|left| within.contains(left));
        let foods = dish.stock.iter().filter_map(|stock| {
            let left = match left(stock)? {
                0 => "last day".to_owned(),
                1 => "1 day left".to_owned(),
                days => format!("{days} days left"),
            };
            Some(format!("{} ({left})", stock.name))
        });
        let foods = foods.collect_vec();
        (!foods.is_empty()).then(|| format!("Uses up your {}.", join_and(&foods)))
    }

    /// When the person had the dish before, and whether they liked it.
    fn again(&self, dish: &Dish) -> Option<String> {
        let eaten = self.served.request.eaten.iter();
        let days = eaten.filter(|eaten| eaten.recipe == dish.recipe);
        let when = match days.map(|eaten| eaten.days).min()? {
            0 => "today".to_owned(),
            1 => "yesterday".to_owned(),
            days => format!("{days} days ago"),
        };
        let had = match self.liked.contains(&dish.recipe) {
            true => "had and liked",
            false => "had",
        };
        Some(format!("You {had} this {when}."))
    }

    /// What the person's ratings or criticism have to do with the dish.
    fn of_taste(&mut self, dish: &Dish) -> Result<Option<String>, UnknownDish> {
        Ok(
            match (self.served.request.critique, self.served.ranking.source) {
                (Some(critique), _) => self.critique(dish, critique)?,
                (None, TasteSource::Learned) => match self.learned(dish)? {
                    Some(sentence) => Some(sentence),
                    None => self.shared(dish)?,
                },
                (None, TasteSource::Ingredients) => self.shared(dish)?,
                (None, TasteSource::None) => None,
            },
        )
    }

    /// "Like X, but N ...": the difference to the criticised dish in the criticised respect,
    /// per portion of each dish.
    fn critique(&self, dish: &Dish, critique: Critique) -> Result<Option<String>, UnknownDish> {
        let bar = self.assistant.pipeline.catalogue.recipe(critique.recipe)?;
        let mine = match critique.change {
            Change::Quicker => dish.minutes,
            Change::Lighter => Some(dish.portion_kcal),
            Change::LessFat => Some(dish.fat),
        };
        Ok(measured(critique.change, bar, &self.served.request)
            .zip(mine)
            .map(|(bar_has, mine)| critique_sentence(&bar.name, critique.change, bar_has - mine)))
    }

    /// Counterfactual reason when the learned model ordered the list: the first of the most
    /// similar liked dishes whose rating, left out, drops this dish; then the first of them
    /// that people who liked it also liked this dish, counted in the training ratings.
    fn learned(&mut self, dish: &Dish) -> Result<Option<String>, UnknownDish> {
        let mut considered = self.nearest(dish.recipe)?;
        considered.truncate(self.assistant.config.explain_likes);
        let assistant = self.assistant;
        let catalogue = &assistant.pipeline.catalogue;
        let decisive = considered
            .iter()
            .map(|&liked| {
                let list = self.list_without(liked)?;
                Ok::<_, UnknownDish>((!list.contains(&dish.recipe)).then_some(liked))
            })
            .find_map(Result::transpose)
            .transpose()?;
        if let Some(liked) = decisive {
            return Ok(Some(format!(
                "Suggested because you liked {}; without that rating it would not be on the list.",
                catalogue.recipe(liked)?.name
            )));
        }
        considered
            .into_iter()
            .map(|liked| (liked, assistant.likes.both(liked, dish.recipe)))
            .find(|(_, people)| *people > 0)
            .map(|(liked, people)| {
                let who = match people {
                    1 => "1 person".to_owned(),
                    people => format!("{people} people"),
                };
                let name = &catalogue.recipe(liked)?.name;
                Ok(format!("{who} who liked {name} also liked this."))
            })
            .transpose()
    }

    /// Ingredients shared with the nearest liked dish that shares any, rarest first. A staple the
    /// person is only assumed to have says nothing about their taste, so it does not count.
    fn shared(&self, dish: &Dish) -> Result<Option<String>, UnknownDish> {
        let catalogue = &self.assistant.pipeline.catalogue;
        let named = |name| dish.uses.contains(name) || dish.missing.contains(name);
        let sentence = |liked| {
            let liked = catalogue.recipe(liked)?;
            let shared = catalogue
                .ingredients(liked)
                .filter(|ingredient| named(&ingredient.name))
                .sorted_by_key(|ingredient| (ingredient.dishes.len(), &ingredient.name))
                .take(self.assistant.config.explain_shared)
                .map(|ingredient| ingredient.name.clone())
                .collect_vec();
            let both = join_and(&shared);
            let name = &liked.name;
            Ok((!shared.is_empty())
                .then(|| format!("Close to {name}, which you liked: both use {both}.")))
        };
        self.nearest(dish.recipe)?
            .into_iter()
            .map(sentence)
            .find_map(Result::transpose)
            .transpose()
    }

    /// The request's facts that hold for this dish: the energy left and the pantry it uses.
    ///
    /// The energy left is stated as exact only when the dish's grams are measured or chosen;
    /// an estimated serving makes the fit approximate.
    fn functional(&self, dish: &Dish) -> String {
        let request = &self.served.request;
        let fits = request.left.map(|left| {
            let fit = match dish.serving {
                Serving::Measured | Serving::Chosen => "Fits",
                Serving::Similar => "Fits about",
            };
            let targets = self.assistant.pipeline.day.targets(request);
            let aim = targets.kcal.unwrap_or(left.kcal.into_inner()).round();
            match request.meal {
                Some(meal) => format!("{fit} a {meal}'s share of {aim} kcal"),
                None => format!("{fit} your {aim} kcal left"),
            }
        });
        let uses = (!dish.uses.is_empty()).then(|| join_and(&dish.uses));
        match (fits, uses) {
            (None, None) => "Passes every limit you set.".to_owned(),
            (None, Some(uses)) => format!("Uses your {uses}."),
            (Some(fits), None) => format!("{fits}."),
            (Some(fits), Some(uses)) => format!("{fits} and uses your {uses}."),
        }
    }

    /// The liked dishes most similar to `dish`, most similar first; ties go to the lower number.
    fn nearest(&self, dish: u32) -> Result<Vec<u32>, UnknownDish> {
        let content = &self.assistant.pipeline.content;
        let alike = content.similarity(dish, &self.liked)?;
        Ok(izip!(alike, &self.liked)
            .sorted_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)))
            .map(|(_, &liked)| liked)
            .filter(|&liked| liked != dish)
            .collect())
    }

    /// The dishes listed when the rating of `liked` is left out.
    fn list_without(&mut self, liked: u32) -> Result<&[u32], UnknownDish> {
        Ok(match self.without.entry(liked) {
            Entry::Occupied(list) => list.into_mut(),
            Entry::Vacant(list) => {
                let Served {
                    request,
                    candidates,
                    ranking,
                    ..
                } = self.served;
                let pipeline = &self.assistant.pipeline;
                let ranking = pipeline.rank_without(candidates, request, &ranking.kept, liked)?;
                list.insert(ranking.dishes)
            }
        })
    }
}

/// The sentence for a criticised dish, given the gain in the criticised respect.
///
/// A gain below one unit is "a little", because a whole number of units would misstate it.
fn critique_sentence(bar: &str, change: Change, gain: f32) -> String {
    let (word, unit, per_portion) = match change {
        Change::Quicker => ("quicker", "minutes", ""),
        Change::Lighter => ("lighter", "kcal", " per portion"),
        Change::LessFat => ("less fat", "g", " per portion"),
    };
    let amount = match gain < 1.0 {
        true => "a little".to_owned(),
        false => format!("{} {unit}", gain.round()),
    };
    format!("Like {bar}, but {amount} {word}{per_portion}.")
}

/// The time and energy a dish exceeds, as words for a sentence.
pub(super) fn excess_words(Excess { minutes, kcal, .. }: Excess) -> String {
    let minutes = (minutes > 0).then(|| format!("{minutes} minutes longer than you asked"));
    let kcal = (kcal > 0).then(|| format!("{kcal} kcal more than you have left"));
    minutes.into_iter().chain(kcal).join(" and ")
}

/// Items joined as an English list: "a", "a and b", "a, b and c".
fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_critique_states_its_gain_and_calls_less_than_one_unit_a_little() {
        for (change, gain, sentence) in [
            (
                Change::Lighter,
                37.0,
                "Like Penne, but 37 kcal lighter per portion.",
            ),
            (
                Change::LessFat,
                4.6,
                "Like Penne, but 5 g less fat per portion.",
            ),
            (Change::Quicker, 12.0, "Like Penne, but 12 minutes quicker."),
            (
                Change::LessFat,
                0.4,
                "Like Penne, but a little less fat per portion.",
            ),
            (
                Change::Lighter,
                0.99,
                "Like Penne, but a little lighter per portion.",
            ),
        ] {
            assert_eq!(critique_sentence("Penne", change, gain), sentence);
        }
    }
}
