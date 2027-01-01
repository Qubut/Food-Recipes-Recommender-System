//! The assistant answers a request with dishes, a reason for each, the closest dishes when
//! nothing fits, a shopping plan, and a name search for logging a meal. Which dishes, and in which
//! order, is the pipeline's; the assistant writes its results for a person.
//!
//! Everything it reads is one value, built ahead of time and stored as one file, so answering
//! needs neither the tables nor the training library, and starting costs only reading the file.

pub mod api;
pub mod catalogue;
pub mod content;
pub mod domain;
mod explain;
pub mod likes;
pub mod limits;
pub mod meals;
pub mod pipeline;
mod plan;
pub mod relaxation;
pub mod retrieval;
pub mod taste;

use std::collections::{BTreeMap, BTreeSet};

use filtering::{Choice, Dish as Held, Verdict, person_verdict};
use itertools::{Itertools, izip};
use memchr::memmem::Finder;
/// Why bytes are not an assistant, or an assistant cannot become bytes.
pub use postcard::Error as FormatError;
use serde::{Deserialize, Serialize};

use crate::api::{
    Answer, Defaults, Dish, Found, LimitView, Relaxation, RelaxationKind, Serving, Stock, Trace,
};
use crate::catalogue::{Aliases, Recipe, Swap, UnknownDish};
use crate::domain::Request;
use crate::explain::{Explainer, excess_words};
use crate::likes::Likes;
use crate::pipeline::{Pipeline, Ranking};
use crate::retrieval::Candidates;

/// The link pattern and the sizes of lists and reasons.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssistantConfig {
    /// Link to a dish, with `{slug}` replaced by the dish's slug.
    pub url: String,
    /// Most dishes a name search returns.
    pub find_limit: usize,
    /// Dishes in a shopping plan.
    pub plan_size: usize,
    /// Weight of the share of missing ingredients the plan already buys, from zero to one, which is
    /// the largest weight the person gave.
    pub plan_share: f32,
    /// Liked dishes compared when a reason is written.
    pub explain_likes: usize,
    /// Shared ingredients named in a reason.
    pub explain_shared: usize,
    /// Days left from which a reason says that a dish uses up a food in time.
    pub explain_soon: i64,
}

/// A checked request with what every stage made of it. All outputs are written from one.
struct Served<'a> {
    /// The request with its pantry in canonical names, as the dishes name their ingredients.
    request: Request,
    /// Every food of the pantry with its canonical name, the ones that spoil first in front.
    pantry: Vec<(String, Stock)>,
    candidates: Candidates<'a>,
    ranking: Ranking,
}

/// The assistant. It never changes, so one instance serves all requests.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assistant {
    pub config: AssistantConfig,
    pub pipeline: Pipeline,
    pub aliases: Aliases,
    /// What each staple holds: an ingredient so many dishes use that it counts as at home.
    pub staples: BTreeMap<String, Held>,
    /// Who liked which dish in the training ratings.
    pub likes: Likes,
    /// What an ingredient list cannot show about a diet, as sentences for the person.
    pub unchecked: BTreeMap<Choice, Vec<String>>,
}

impl Assistant {
    /// Reads what [`Assistant::to_bytes`] wrote. Bytes of another version are an error.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FormatError> {
        postcard::from_bytes(bytes)
    }

    /// The whole assistant as one block of bytes. Only the same version of the program reads it
    /// back, since the format carries no field names.
    pub fn to_bytes(&self) -> Result<Vec<u8>, FormatError> {
        postcard::to_stdvec(self)
    }

    /// Values a page starts from until the person changes them.
    pub fn defaults(&self) -> Defaults {
        self.pipeline.day.defaults
    }

    /// The diets and allergies a person can choose, in name order, with the ones they relate to.
    pub fn limits(&self) -> Vec<LimitView> {
        limits::views(&self.unchecked)
    }

    /// Runs the stages for a request. This is the one place a request is checked: one that
    /// names a dish outside the catalogue is refused.
    fn serve(&self, request: &Request) -> Result<Served<'_>, UnknownDish> {
        let known = |recipe| self.pipeline.catalogue.recipe(recipe).map(drop);
        request.named().try_for_each(known)?;
        let foods = request.pantry.iter();
        let foods = foods.map(|(name, &days)| (self.aliases.canonical(name), name, days));
        let foods = foods.collect_vec();
        let stock = |(food, name, days): &(String, &String, u32)| {
            let stock = Stock {
                name: (*name).clone(),
                days_left: self.pipeline.catalogue.days_left(food, *days),
            };
            (food.clone(), stock)
        };
        let soonest = |(_, stock): &(String, Stock)| stock.days_left.unwrap_or(i64::MAX);
        let pantry = foods.iter().map(stock).sorted_by_key(soonest).collect();
        // Of two names for one food, the one that has been there longer counts.
        let foods = foods.into_iter().map(|(food, _, days)| (food, days));
        let request = Request {
            pantry: foods.into_grouping_map().max().into_iter().collect(),
            ..request.clone()
        };
        let candidates = self.pipeline.retrieve(&request);
        let ranking = self.pipeline.rank(&candidates, &request)?;
        Ok(Served {
            request,
            pantry,
            candidates,
            ranking,
        })
    }

    /// The list for a request, each dish with its reason, the amounts for one portion and
    /// what is still to buy. An empty list carries the closest dishes, when there are any.
    pub fn answer(&self, request: &Request) -> Result<Answer, UnknownDish> {
        let served = self.serve(request)?;
        let picks = served.ranking.dishes.iter();
        let picks = picks.map(|&dish| (&self.pipeline.catalogue.recipes[dish as usize], None));
        let dishes = self.dishes(&served, picks)?;
        let relaxation = match dishes.is_empty() {
            true => self.relaxation(&served)?,
            false => None,
        };
        Ok(Answer {
            source: served.ranking.source,
            pantry: served.pantry.into_iter().map(|(_, stock)| stock).collect(),
            dishes,
            relaxation,
        })
    }

    /// How many dishes each stage left for a request, and what each rule of filtering removes. It
    /// runs the same ranking as `answer`.
    pub fn trace(&self, request: &Request) -> Result<Trace, UnknownDish> {
        let served = self.serve(request)?;
        Ok(Trace {
            source: served.ranking.source,
            stages: served.ranking.stages.into(),
            removed: self.pipeline.removed(&served.candidates, &served.request),
        })
    }

    /// Recipes whose name contains every word of `text`, ignoring case. Names that start
    /// with the text come first, then shorter names, at most `find_limit` of them.
    pub fn find(&self, text: &str) -> Vec<Found> {
        let text = text.to_lowercase();
        let words = text.split_whitespace().collect_vec();
        let phrase = words.join(" ");
        let finders = words.iter().map(Finder::new).collect_vec();
        let catalogue = &self.pipeline.catalogue;
        let holds_all = |name: &str| {
            let mut finders = finders.iter();
            finders.all(|word| word.find(name.as_bytes()).is_some())
        };
        izip!(catalogue.names.lines(), &catalogue.recipes)
            .filter(|(name, _)| !words.is_empty() && holds_all(name))
            .k_smallest_by_key(self.config.find_limit, |(name, recipe)| {
                let later = !name.starts_with(&phrase);
                (later, name.chars().count(), recipe.recipe)
            })
            .map(|(_, recipe)| Found::from(recipe))
            .collect()
    }

    /// The catalogue entry of one recipe, in the shape a search returns. An unknown number is
    /// a request fault, so the caller can refuse it without trusting the client's numbers.
    pub fn catalogue_entry(&self, recipe: u32) -> Result<Found, UnknownDish> {
        self.pipeline.catalogue.recipe(recipe).map(Found::from)
    }

    /// What to offer when nothing fits: dishes one swap makes fit, or else the ones that exceed
    /// the time or energy left by the least.
    fn relaxation(&self, served: &Served) -> Result<Option<Relaxation>, UnknownDish> {
        let most = self.pipeline.config.k;
        let (candidates, request) = (&served.candidates, &served.request);
        let swaps = relaxation::swapped(candidates, request)
            .take(most)
            .collect_vec();
        if let Some((_, Swap { from, to, .. })) = swaps.first() {
            let picks = swaps.iter().map(|(recipe, Swap { from, to, .. })| {
                let reason = format!("Uses {to} instead of {from}, which your limits allow.");
                (recipe, Some(reason))
            });
            return Ok(Some(Relaxation {
                kind: RelaxationKind::Swap,
                message: format!("No dish fits. With {to} instead of {from}, this one does."),
                dishes: self.dishes(served, picks)?,
            }));
        }
        let over = relaxation::over_budget(candidates, request);
        let picks = over.iter().take(most).map(|&excess| {
            let reason = format!("Passes every limit, but is {}.", excess_words(excess));
            let recipe = &candidates.catalogue.recipes[excess.recipe as usize];
            (recipe, Some(reason))
        });
        let dishes = self.dishes(served, picks)?;
        Ok(over.first().map(|&first| Relaxation {
            kind: RelaxationKind::Thresholds,
            message: format!("No dish fits. This one is {}.", excess_words(first)),
            dishes,
        }))
    }

    /// Writes each dish with its amounts, its ingredients and the reason it comes with, or else the
    /// one the ranking gives.
    fn dishes<'a>(
        &self,
        served: &Served,
        picks: impl IntoIterator<Item = (&'a Recipe, Option<String>)>,
    ) -> Result<Vec<Dish>, UnknownDish> {
        let mut explainer = Explainer::new(self, served);
        let home = self.at_home(&served.request);
        let written = picks.into_iter().map(|(recipe, given)| {
            let dish = self.dish(recipe, served, &home);
            let reason = given.map_or_else(|| explainer.reason(&dish), Ok)?;
            Ok(Dish { reason, ..dish })
        });
        written.collect()
    }

    /// The dish with its portion amounts and the split of its ingredients; the reason is
    /// filled later.
    fn dish(&self, recipe: &Recipe, served: &Served, home: &BTreeSet<String>) -> Dish {
        let request = &served.request;
        let grams = recipe.grams(request);
        let per_100 = |value: f32| value * grams / 100.0;
        let catalogue = &self.pipeline.catalogue;
        let held = &catalogue.held[recipe.held as usize];
        let unsettled = held.check_label(&served.candidates.choices);
        let own = izip!(&recipe.ingredients, catalogue.ingredients(recipe));
        let own = own.filter(|(place, _)| served.candidates.owns(**place));
        let own = own.map(|(_, ingredient)| ingredient).collect_vec();
        let used = |food: &String| own.iter().any(|ingredient| ingredient.kinds.contains(food));
        let stock = served.pantry.iter().filter(|(food, _)| used(food));
        Dish {
            recipe: recipe.recipe,
            name: recipe.name.clone(),
            url: self.config.url.replace("{slug}", &recipe.slug),
            grams,
            serving: request
                .portion
                .map_or(recipe.serving_source, |_| Serving::Chosen),
            portion_kcal: per_100(recipe.kcal),
            protein: per_100(recipe.protein),
            carbohydrates: per_100(recipe.carbohydrates),
            fat: per_100(recipe.fat),
            minutes: recipe.minutes,
            steps: recipe.steps,
            stock: stock.map(|(_, stock)| stock.clone()).collect(),
            uses: own.iter().map(|own| own.name.clone()).collect(),
            missing: self.missing(recipe, served, home).cloned().collect(),
            check_label: unsettled.iter().map(ToString::to_string).collect(),
            reason: String::new(),
        }
    }

    /// The ingredients of a dish still to buy: neither covered by the pantry nor assumed at `home`.
    fn missing<'a>(
        &'a self,
        recipe: &'a Recipe,
        served: &'a Served,
        home: &'a BTreeSet<String>,
    ) -> impl Iterator<Item = &'a String> {
        izip!(
            &recipe.ingredients,
            self.pipeline.catalogue.ingredients(recipe)
        )
        .filter(|(place, _)| !served.candidates.owns(**place))
        .map(|(_, ingredient)| ingredient)
        .filter(|ingredient| ingredient.kinds.is_disjoint(home))
        .map(|ingredient| &ingredient.name)
    }

    /// The canonical ingredients a person is assumed to have: the pantry, and each staple whose
    /// class none of the requested limits forbids. A vegan's home is never assumed to hold egg
    /// or butter, and the shopping plan buys whatever is not assumed.
    pub fn at_home(&self, request: &Request) -> BTreeSet<String> {
        let limits: Vec<Choice> = request.limits.iter().copied().collect();
        let staples = self.staples.iter();
        let allowed = staples.filter(|(_, held)| person_verdict(&limits, held) == Verdict::Allowed);
        let mut home = self.aliases.canonical_all(request.pantry.keys());
        home.extend(allowed.map(|(name, _)| name.clone()));
        home
    }
}

/// The public face of a dish: its name, nutrition per 100 g and its own serving.
impl From<&Recipe> for Found {
    fn from(recipe: &Recipe) -> Self {
        Self {
            recipe: recipe.recipe,
            name: recipe.name.clone(),
            kcal: recipe.kcal,
            protein: recipe.protein,
            carbohydrates: recipe.carbohydrates,
            fat: recipe.fat,
            minutes: recipe.minutes,
            grams: recipe.serving,
        }
    }
}
