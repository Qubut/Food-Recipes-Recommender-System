//! Tells which recipes of two sources are the same.
//!
//! Their numbers have nothing in common, and a title alone misleads: a recipe is renamed, or two
//! recipes carry the same title. So the title and the directions of each recipe become text
//! embeddings, and two recipes are the same when each is the nearest of the other and they are
//! close enough.

use std::num::NonZeroUsize;
use std::path::PathBuf;

use burn::prelude::{Device, Int, Tensor};
use itertools::Itertools;
use minilm_burn::{MiniLmModel, MiniLmVariant, mean_pooling, normalize_l2, tokenize_batch};
use polars::prelude::{DataFrame, df};
use serde::Deserialize;
use snafu::ResultExt;

use super::{EmbedderSnafu, ModelError, ReadbackSnafu};

/// Where the matches are kept and when two recipes count as the same.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchingConfig {
    pub table: PathBuf,
    /// Least similarity of the same recipe in two sources. Equal texts have a similarity of one.
    pub close: f32,
    /// Texts embedded, and recipes compared with all others, at a time.
    pub batch: NonZeroUsize,
}

impl MatchingConfig {
    /// The `recipe_id` of every crawled recipe that is one of the `known` recipes, with the `slug`
    /// of that recipe. Both tables tell the `name` and the `directions` of a recipe.
    ///
    /// The first call downloads the embedding model.
    pub fn matches(&self, crawl: &DataFrame, known: &DataFrame) -> Result<DataFrame, ModelError> {
        let device = Device::default();
        let (model, tokenizer) =
            MiniLmModel::pretrained(&device, MiniLmVariant::L6, None).context(EmbedderSnafu)?;
        let embedded = |texts: &[&str]| {
            let (words, present) = tokenize_batch(&tokenizer, texts, &device);
            let read = model.forward(words, present.clone(), None);
            normalize_l2(mean_pooling(read.hidden_states, present))
        };
        let vectors = |recipes: &DataFrame| -> Result<Tensor<2>, ModelError> {
            let texts = |column| {
                let texts = recipes.column(column)?.str()?.iter();
                let texts = texts.map(|text| text.unwrap_or_default().replace("<br>", " "));
                let texts = texts.collect_vec();
                let texts = texts.iter().map(String::as_str).collect_vec();
                Ok(Tensor::cat(
                    texts.chunks(self.batch.get()).map(embedded).collect(),
                    0,
                ))
            };
            let both = ["name", "directions"].into_iter().map(texts);
            let both = both.collect::<Result<_, ModelError>>()?;
            Ok(normalize_l2(Tensor::cat(both, 1)))
        };
        let found = self.same(&vectors(crawl)?, &vectors(known)?)?;
        let (ids, slugs) = (
            crawl.column("recipe_id")?.i64()?,
            known.column("slug")?.str()?,
        );
        let (ids, slugs): (Vec<_>, Vec<_>) = found
            .into_iter()
            .map(|(crawled, recipe)| (ids.get(crawled), slugs.get(recipe)))
            .unzip();
        Ok(df!["recipe_id" => ids, "slug" => slugs]?)
    }

    /// The rows of two tables of unit vectors that are each other's nearest and close enough.
    fn same(
        &self,
        ones: &Tensor<2>,
        others: &Tensor<2>,
    ) -> Result<Vec<(usize, usize)>, ModelError> {
        let nearest = |from: &Tensor<2>, to: &Tensor<2>| -> (Tensor<2>, Tensor<2, Int>) {
            let to = to.clone().transpose();
            let parts = from.clone().split(self.batch.get(), 0).into_iter();
            let best = parts.map(|part| part.matmul(to.clone()).max_dim_with_indices(1));
            let (similarity, rows) = best.unzip();
            (Tensor::cat(similarity, 0), Tensor::cat(rows, 0))
        };
        let (similarity, other) = nearest(ones, others);
        let (_, back) = nearest(others, ones);
        let own = Tensor::arange(0..ones.dims()[0] as i64, &ones.device()).unsqueeze_dim(1);
        let chosen_back = back.gather(0, other.clone()).equal(own);
        let same = chosen_back.bool_and(similarity.greater_equal_elem(self.close));
        let rows = other.mask_fill(same.bool_not(), -1).into_data();
        let rows = rows
            .convert::<i64>()
            .try_to_vec::<i64>()
            .context(ReadbackSnafu)?;
        let found = rows.into_iter().enumerate();
        Ok(found
            .filter_map(|(one, other)| Some((one, other.try_into().ok()?)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_close_recipes_that_choose_each_other_are_the_same() {
        let config = MatchingConfig {
            table: PathBuf::new(),
            close: 0.95,
            batch: 2.try_into().unwrap(),
        };
        let vectors = |rows| normalize_l2(Tensor::<2>::from_floats(rows, &Device::default()));
        // The first two crawled recipes are nearest to the same one, and the last is close to none.
        let crawl = vectors([[1.0, 0.1], [1.0, 0.0], [-1.0, 1.0], [0.0, 1.0]]);
        let known = vectors([[0.0, 1.0], [1.0, 0.0], [-1.0, 0.0], [0.3, -1.0]]);
        assert_eq!(config.same(&crawl, &known).unwrap(), [(1, 1), (3, 0)]);
    }
}
