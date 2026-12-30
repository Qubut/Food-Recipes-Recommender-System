//! Shopping plans: a few dishes from the admitted pool that share what they still need to
//! buy, and the list of that purchase, each ingredient once.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use itertools::Itertools;
use scoring::{Wish, missed, points, share};

use crate::Assistant;
use crate::api::{Plan, Purchase};
use crate::catalogue::UnknownDish;
use crate::domain::Request;

impl Assistant {
    /// A plan of `plan_size` dishes from the admitted pool and what is left to buy for them.
    ///
    /// Each pick is the dish that misses the fewest points, `plan_share` of them for the share of
    /// its missing ingredients that the picks so far already buy. The first pick is the
    /// best-scored dish, because no purchase is shared yet.
    pub fn plan(&self, request: &Request) -> Result<Plan, UnknownDish> {
        let served = self.serve(request)?;
        let home = self.at_home(&served.request);
        let pool = served.ranking.pool.iter();
        let mut open = pool
            .map(|dish| {
                let recipe = &self.pipeline.catalogue.recipes[dish.recipe as usize];
                let needs: BTreeSet<_> = self.missing(recipe, &served, &home).collect();
                let missed = missed(served.candidates.weights, dish.features);
                (recipe, missed, needs)
            })
            .collect_vec();
        let whole = share(self.config.plan_share);
        let mut bought = BTreeSet::new();
        let picks = std::iter::from_fn(|| {
            // The first of equal dishes, which is the better-scored one.
            let best = open.iter().position_min_by_key(|(_, missed, needs)| {
                let shared = needs.intersection(&bought).count() as u32;
                let bought = points(Wish::most(whole, shared, needs.len() as u32));
                missed + u64::from(whole - bought)
            })?;
            let (recipe, _, needs) = open.remove(best);
            bought.extend(needs);
            Some((recipe, None))
        });
        let picks = picks.take(self.config.plan_size).collect_vec();
        let dishes = self.dishes(&served, picks)?;
        let shopping = dishes
            .iter()
            .flat_map(|dish| dish.missing.iter().map(|item| (item, dish.name.clone())))
            .into_group_map()
            .into_iter()
            .sorted_by_key(|(ingredient, dishes)| (Reverse(dishes.len()), *ingredient))
            .map(|(ingredient, dishes)| Purchase {
                ingredient: ingredient.clone(),
                dishes,
            })
            .collect();
        Ok(Plan { dishes, shopping })
    }
}
