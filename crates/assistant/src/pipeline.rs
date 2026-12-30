//! The recommender as the four standard stages: retrieval, filtering, scoring, ordering.
//!
//! Retrieval makes every dish a candidate and says what its portion costs. Filtering is the one
//! stage that removes a dish for a reason the person gave, and nothing after it adds one. Scoring
//! ranks what is left and keeps a pool, and ordering picks the list from the pool. When the list
//! is empty, relaxation offers dishes over the energy or time left, or with one ingredient
//! swapped, and never one a diet or an allergy forbids.
//!
//! The decisions of the last three stages are the proved functions of the crates `filtering`,
//! `scoring` and `ordering`; this module gives them the dishes and models they decide on.

use std::collections::BTreeSet;

use filtering::{Candidate as Cost, Rule, keeps, only, permits, removers};
use itertools::{Itertools, izip};
use ordering::rounds;
use scoring::{Features, missed_for_the_list, missed_in, share};
use serde::{Deserialize, Serialize};

use crate::api::{Removal, Stage, StageName, TasteSource};
use crate::catalogue::{Catalogue, Recipe, UnknownDish};
use crate::content::{Content, ContentConfig};
use crate::domain::{Change, Request};
use crate::meals::Day;
use crate::retrieval::Candidates;
use crate::taste::Taste;

/// A kept dish with what it gives once the ratings are read.
#[derive(Debug, Clone, Copy)]
pub struct Scored {
    pub recipe: u32,
    pub features: Features,
}

/// How many dishes each stage passes on, and how time changes what a dish is worth.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipelineConfig {
    /// Liked dishes from which the learned model replaces ingredient similarity.
    pub switch_at: usize,
    /// Best-scored dishes that ordering may choose from.
    pub pool: usize,
    /// Length of the list.
    pub k: usize,
    /// Days after which a dish the person ate counts half as familiar, so it comes back with time.
    pub familiar_days: f32,
    /// Days a food is taken to keep when nobody knows it, or when it is past its time: long enough
    /// that no dish is hurried to use it.
    pub keeps_long: u32,
}

/// Everything a ranking reads. A request may only name dishes of the catalogue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pipeline {
    pub catalogue: Catalogue,
    pub day: Day,
    pub content: Content,
    pub neutral: ContentConfig,
    pub taste: Taste,
    pub config: PipelineConfig,
}

/// The chosen list with what each stage left on the way.
#[derive(Debug, Clone)]
pub struct Ranking {
    /// The model that scored the taste.
    pub source: TasteSource,
    /// The dishes filtering left.
    pub kept: Vec<u32>,
    /// The list, in the order it was picked. Empty when filtering left nothing.
    pub dishes: Vec<u32>,
    /// The scored dishes the list was picked from, best first.
    pub pool: Vec<Scored>,
    /// The four stages in the order they run.
    pub stages: [Stage; 4],
}

/// The energy and time a request leaves, as rules. These are the ones relaxation leaves out.
pub(crate) fn budget(request: &Request) -> Vec<Rule> {
    let energy = request
        .left
        .map(|left| Rule::Energy(left.kcal.into_inner() as u64));
    let time = request
        .max_minutes
        .map(|most| Rule::Time(most.into_inner() as u32));
    energy.into_iter().chain(time).collect()
}

/// What the rules read of a candidate once the person's ratings and criticism count.
pub(crate) fn costs(candidates: &Candidates, request: &Request) -> impl Fn(&Recipe) -> Cost {
    let refused: BTreeSet<u32> = request.refused().collect();
    move |recipe| Cost {
        refused: refused.contains(&recipe.recipe),
        lowered: request
            .critique
            .and_then(|critique| lowered(critique.change, recipe, request)),
        ..candidates.costs[recipe.recipe as usize]
    }
}

/// What `change` asks to lower, in thousandths, so that a dish lower by a fraction counts as lower.
fn lowered(change: Change, recipe: &Recipe, request: &Request) -> Option<u64> {
    measured(change, recipe, request).map(|amount| (amount * 1000.0) as u64)
}

/// What `change` asks to lower, for the portion the request asks for. A duration can be unknown.
pub(crate) fn measured(change: Change, recipe: &Recipe, request: &Request) -> Option<f32> {
    let per_portion = |per_100: f32| Some(per_100 * recipe.grams(request) / 100.0);
    match change {
        Change::Quicker => recipe.minutes,
        Change::Lighter => per_portion(recipe.kcal),
        Change::LessFat => per_portion(recipe.fat),
    }
}

/// The lowest and the highest of `values`.
fn ends(values: impl Iterator<Item = f32>) -> (f32, f32) {
    values.fold((f32::MAX, f32::MIN), |(low, high), value| {
        (low.min(value), high.max(value))
    })
}

/// Maps the values between two ends onto zero to one. A constant maps to zero, so it cannot change
/// an order.
fn scale((low, high): (f32, f32)) -> impl Fn(f32) -> f32 {
    move |value| (value - low) / (high - low).max(f32::MIN_POSITIVE)
}

impl Pipeline {
    /// The first stage: every dish with what it costs and gives before any rating counts. One result
    /// serves every ranking of the same request, so leaving a rating out does not repeat it.
    pub fn retrieve(&self, request: &Request) -> Candidates<'_> {
        Candidates::new(self, request)
    }

    /// Every rule of a request besides its diets and allergies.
    fn asked(&self, request: &Request) -> Vec<Rule> {
        let critique = request.critique.map(|critique| {
            let criticised = &self.catalogue.recipes[critique.recipe as usize];
            Rule::Critique(lowered(critique.change, criticised, request))
        });
        budget(request)
            .into_iter()
            .chain([Rule::Refused, Rule::Meal])
            .chain(critique)
            .collect()
    }

    /// For each diet, allergy and rule of the request, how many candidates it removes, and how
    /// many of those nothing else removes.
    ///
    /// Candidates that hold the same classes and pass the same rules are removed by the same
    /// ones, so each such group is decided once.
    pub fn removed(&self, candidates: &Candidates, request: &Request) -> Vec<Removal> {
        let rules = self.asked(request);
        let choices = &candidates.choices;
        let verdicts = choices
            .iter()
            .map(|choice| &self.catalogue.verdicts[choice]);
        let verdicts = verdicts.collect_vec();
        let mut groups = vec![None; self.catalogue.held.len() << rules.len()];
        let costs = costs(candidates, request);
        self.catalogue.recipes.iter().for_each(|recipe| {
            let cost = costs(recipe);
            let passed = rules.iter().map(|&rule| usize::from(permits(rule, cost)));
            let group = passed.fold(recipe.held as usize, |group, passed| group << 1 | passed);
            groups[group].get_or_insert((recipe.held, cost, 0)).2 += 1;
        });
        let groups = groups
            .into_iter()
            .flatten()
            .map(|(held, cost, dishes): (u32, Cost, u32)| {
                let judged = verdicts.iter().map(|judged| judged[held as usize]);
                (removers(&judged.collect_vec(), &rules, cost), dishes)
            })
            .collect_vec();
        let dishes = |by: &dyn Fn(&[bool]) -> bool| -> u32 {
            let removed = groups.iter().filter(|(gone, _)| by(gone));
            removed.map(|(_, dishes)| dishes).sum()
        };
        let choices = choices.iter().map(ToString::to_string);
        choices
            .chain(rules.iter().map(ToString::to_string))
            .enumerate()
            .map(|(place, rule)| Removal {
                rule,
                removed_any: dishes(&|gone| gone[place]),
                removed_only: dishes(&|gone| only(gone) == Some(place)),
            })
            .collect()
    }

    /// How well every dish suits the request's ratings or criticism, and the model that says so.
    ///
    /// The learned model speaks for the dishes somebody has liked and ingredient similarity for
    /// the rest, both on the scale from zero to one.
    fn preference(&self, request: &Request) -> Result<(TasteSource, Vec<f32>), UnknownDish> {
        let similar = match (request.critique, request.verdicts.as_slice()) {
            (Some(critique), _) => self.content.similar(critique.recipe)?,
            (None, []) => return Ok((TasteSource::None, vec![0.0; self.catalogue.recipes.len()])),
            (None, verdicts) => self.content.scores(verdicts, &self.neutral)?,
        };
        let history = self.taste.history(&request.verdicts);
        if request.critique.is_some() || history.len() < self.config.switch_at {
            return Ok((TasteSource::Ingredients, similar));
        }
        let learned = self.taste.scores(&history);
        let among = |scores: &[f32]| scale(ends(scores.iter().copied()));
        let (of_similar, of_learned) = (among(&similar), among(&learned));
        let mut liking = similar.into_iter().map(of_similar).collect_vec();
        izip!(&self.taste.dishes, learned)
            .for_each(|(&dish, score)| liking[dish as usize] = of_learned(score));
        Ok((TasteSource::Learned, liking))
    }

    /// Filters, scores and orders `candidates`, which must come from [`Pipeline::retrieve`] for
    /// the same limits, energy, time, portion, pantry and weights as `request`.
    pub fn rank(&self, candidates: &Candidates, request: &Request) -> Result<Ranking, UnknownDish> {
        let kept = self.kept(candidates, request, &self.catalogue.recipes);
        self.order(candidates, request, kept)
    }

    /// The ranking when the rating of `dish` is left out of `request`, whose filtering left `kept`.
    ///
    /// A rating removes no dish but its own, and only when it is a dislike, so no other dish is
    /// filtered again.
    pub fn rank_without(
        &self,
        candidates: &Candidates,
        request: &Request,
        kept: &[u32],
        dish: u32,
    ) -> Result<Ranking, UnknownDish> {
        let mut request = request.clone();
        request.verdicts.retain(|verdict| verdict.recipe != dish);
        let gone = (!kept.contains(&dish)).then_some(self.catalogue.recipe(dish)?);
        let back = self.kept(candidates, &request, gone);
        self.order(candidates, &request, [kept, &back].concat())
    }

    /// Those of `recipes` that filtering leaves.
    fn kept<'a>(
        &self,
        candidates: &Candidates,
        request: &Request,
        recipes: impl IntoIterator<Item = &'a Recipe>,
    ) -> Vec<u32> {
        let (rules, costs) = (self.asked(request), costs(candidates, request));
        let kept = recipes.into_iter().filter(|recipe| {
            let verdict = candidates.verdict(recipe.held);
            keeps(verdict, &rules, costs(recipe))
        });
        kept.map(|recipe| recipe.recipe).collect()
    }

    /// Scores and orders the dishes filtering left.
    fn order(
        &self,
        candidates: &Candidates,
        request: &Request,
        kept: Vec<u32>,
    ) -> Result<Ranking, UnknownDish> {
        let (source, liking) = self.preference(request)?;
        let pool = self.pool(candidates, request, &kept, &liking)?;
        let dishes = self.list(candidates, &pool)?;
        let stages = [
            (StageName::Retrieval, self.catalogue.recipes.len()),
            (StageName::Filtering, kept.len()),
            (StageName::Scoring, pool.len()),
            (StageName::Ordering, dishes.len()),
        ];
        Ok(Ranking {
            source,
            kept,
            dishes,
            pool,
            stages: stages.map(|(name, dishes)| Stage {
                name,
                dishes: dishes as u32,
            }),
        })
    }

    /// The kept dishes that miss the fewest points, best first.
    ///
    /// Taste is measured among the kept dishes. Novelty is how unlike a dish is to those the person
    /// had lately, so a dish they ate comes back with time and every dish is new to somebody who
    /// has logged none. A dish that uses up food about to spoil is not held back for being familiar.
    fn pool(
        &self,
        candidates: &Candidates,
        request: &Request,
        kept: &[u32],
        liking: &[f32],
    ) -> Result<Vec<Scored>, UnknownDish> {
        let of_taste = scale(ends(kept.iter().map(|&recipe| liking[recipe as usize])));
        let fresh = |days: u32| 0.5_f32.powf(days as f32 / self.config.familiar_days);
        let (known, fresh): (Vec<_>, Vec<_>) = request
            .known()
            .map(|dish| (dish.recipe, fresh(dish.days)))
            .unzip();
        let novelty = |recipe: u32| {
            let alike = self.content.similarity(recipe, &known)?;
            let familiar = izip!(alike, &fresh).map(|(alike, fresh)| alike * fresh);
            let new = share(1.0 - familiar.fold(0.0, f32::max));
            Ok(new.max(candidates.rescues[recipe as usize]))
        };
        let taste = |recipe: u32| share(of_taste(liking[recipe as usize]));
        let missed = |recipe: u32| {
            let of_taste = missed_in(candidates.weights.taste, taste(recipe));
            candidates.missed[recipe as usize] + u64::from(of_taste)
        };
        let scored = |(_, recipe)| {
            Ok(Scored {
                recipe,
                features: Features {
                    taste: taste(recipe),
                    novelty: novelty(recipe)?,
                    ..candidates.features[recipe as usize]
                },
            })
        };
        let kept = kept.iter().map(|&recipe| (missed(recipe), recipe));
        kept.k_smallest(self.config.pool).map(scored).collect()
    }

    /// The list, picked from the pool in rounds. A dish's number is its place in the pool, and its
    /// penalty is its likeness to the pick at the weight of novelty.
    fn list(&self, candidates: &Candidates, pool: &[Scored]) -> Result<Vec<u32>, UnknownDish> {
        let weights = candidates.weights;
        let recipes = pool.iter().map(|dish| dish.recipe).collect_vec();
        let first = izip!(0_u32.., pool)
            .map(|(number, dish)| {
                let missed = missed_for_the_list(weights, dish.features);
                (missed, number, missed)
            })
            .sorted_unstable()
            .collect();
        let penalty = |alike| missed_in(weights.novelty, share(1.0 - alike)).into();
        let rounds = rounds(first, self.config.k, &|pick| {
            let alike = self.content.similarity(recipes[pick as usize], &recipes);
            alike.map(|alike| alike.into_iter().map(penalty).collect())
        })?;
        let picks = rounds.iter().map(|round| recipes[round[0].1 as usize]);
        Ok(picks.collect())
    }
}
