//! Learns taste from ratings with Bayesian personalised ranking.
//!
//! A person is the mean of the dishes they liked, so nobody needs a row in a table:
//! someone who rated three dishes a minute ago is scored exactly like someone from the
//! training data, and leaving one rating out is just a shorter history.
//!
//! The score of a dish is how popular it is, which is counted, plus how well it suits the
//! person, which is learned.

use std::num::NonZeroUsize;
use std::path::Path;

use assistant::domain::Verdict;
use assistant::taste::Taste as Learned;
use burn::data::dataloader::DataLoaderBuilder;
use burn::data::dataloader::batcher::Batcher;
use burn::data::dataset::InMemDataset;
use burn::module::Param;
use burn::nn::loss::{Reduction, SoftMarginLoss};
use burn::nn::{Embedding, EmbeddingConfig, Initializer};
use burn::optim::AdamWConfig;
use burn::prelude::{Device, Int, Module, Tensor};
use burn::train::metric::store::{Aggregate, Direction, Split};
use burn::train::metric::{AccuracyMetric, LossMetric};
use burn::train::{
    ClassificationOutput, InferenceStep, Learner, MetricEarlyStoppingStrategy, StoppingCondition,
    SupervisedTraining, TrainOutput, TrainStep,
};
use itertools::Itertools;
use polars::prelude::{ChunkAgg, DataFrame, DataType, IntoLazy, col, concat, lit};
use serde::Deserialize;
use snafu::ResultExt;

use super::baselines::{Popular, PopularConfig};
use super::likes::liked;
use super::{ModelError, ReadbackSnafu, RecordSnafu, TrainingSnafu};

/// The size of the model and how it is trained. A saved model only loads with the size it was
/// trained with.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TasteConfig {
    /// Numbers that describe a dish in each of its two roles.
    pub factors: NonZeroUsize,
    pub init_std: f64,
    /// Most recent liked dishes that describe a person.
    pub history: NonZeroUsize,
    pub epochs: usize,
    /// Epochs without a better validation result after which training ends.
    pub patience: usize,
    /// Length of the list the validation result judges.
    pub k: NonZeroUsize,
    pub batch: NonZeroUsize,
    pub learning_rate: f64,
    pub weight_decay: f32,
    pub seed: u64,
}

/// Dish vectors in their two roles, as part of a history and as a candidate.
///
/// Row `recipes` of `liked` stands for "no dish" and pads short histories.
#[derive(Module, Debug)]
pub struct Taste {
    liked: Embedding,
    candidates: Embedding,
    bias: Embedding,
    /// Length of the list a validation hit is judged by.
    k: usize,
}

/// Histories with the dish each person liked next.
#[derive(Debug, Clone)]
pub struct Next {
    histories: Tensor<2, Int>,
    liked: Tensor<1, Int>,
}

impl TasteConfig {
    /// The liked dishes that describe a person whose `verdicts` are given latest first.
    pub fn history(&self, verdicts: &[Verdict]) -> Vec<u32> {
        let liked = verdicts.iter().filter_map(Verdict::liked);
        liked.take(self.history.get()).collect()
    }

    fn init(&self, recipes: usize, device: &Device) -> Taste {
        let vectors = |rows| {
            EmbeddingConfig::new(rows, self.factors.get())
                .with_initializer(Initializer::Normal {
                    mean: 0.0,
                    std: self.init_std,
                })
                .init(device)
        };
        Taste {
            liked: vectors(recipes + 1),
            candidates: vectors(recipes),
            bias: EmbeddingConfig::new(recipes, 1)
                .with_initializer(Initializer::Zeros)
                .init(device),
            k: self.k.get(),
        }
    }

    /// One row per liked rating dated `first_day` or later: the dish, then the dishes the same
    /// person liked before it, latest first, taken from all of `ratings`. Nothing later than
    /// the dish is in its row.
    fn table(
        &self,
        ratings: &DataFrame,
        recipes: usize,
        first_day: i32,
    ) -> Result<Tensor<2, Int>, ModelError> {
        let earlier = (1..=self.history.get())
            .map(|back| {
                col("recipe")
                    .shift(lit(back as i64))
                    .over([col("user")])
                    .map(|dish| dish.fill_null(lit(recipes as i32)).alias(back.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let columns = std::iter::once(col("recipe"))
            .chain((1..=self.history.get()).map(|back| col(back.to_string())))
            .collect::<Vec<_>>();
        let rows = liked(ratings)
            .sort(["user", "date", "recipe"], Default::default())
            .select([
                col("user"),
                col("recipe").cast(DataType::Int32),
                col("date").cast(DataType::Int32).alias("day"),
            ])
            .with_columns(earlier)
            .filter(
                col("day")
                    .gt_eq(lit(first_day))
                    .and(col("1").neq(lit(recipes as i32))),
            )
            .select(columns)
            .collect()?;
        let device = Device::default();
        let columns = rows
            .columns()
            .iter()
            .map(|column| {
                let dishes: Vec<i32> = column.i32()?.into_no_null_iter().collect();
                Ok(Tensor::<1, Int>::from_ints(dishes.as_slice(), &device))
            })
            .collect::<Result<Vec<_>, ModelError>>()?;
        Ok(Tensor::stack(columns, 1))
    }

    /// Trains on `train` until lists for the people in `validation` have not improved for
    /// `patience` epochs. With `patience` equal to the configured epochs it never stops early.
    ///
    /// Validation histories are the ratings in `train` before the validation period followed
    /// by the validation ratings, so each validation rating is scored with what came before it.
    ///
    /// Popularity is counted on `train` alone, so it knows nothing of the validation period.
    pub fn train(
        &self,
        train: &DataFrame,
        validation: &DataFrame,
        recipes: usize,
        popular: &PopularConfig,
        directory: &Path,
        patience: usize,
    ) -> Result<Taste, ModelError> {
        let device = Device::default();
        device.seed(self.seed);
        let mut model = self.init(recipes, &device.clone().autodiff());
        let popular = Popular::fit(train, recipes, popular)?;
        let popular = popular.scores().mapv(f32::ln_1p).to_vec();
        let popular = Tensor::<1>::from_floats(popular.as_slice(), &model.bias.weight.device());
        model.bias.weight = Param::from_tensor(popular.unsqueeze_dim(1));
        let days = validation.column("date")?.cast(&DataType::Int32)?;
        let validation_from = days.i32()?.min().unwrap_or(i32::MAX);
        let before_validation = train
            .clone()
            .lazy()
            .filter(col("date").cast(DataType::Int32).lt(lit(validation_from)))
            .collect()?;
        let scored_with_history = concat(
            [before_validation.lazy(), validation.clone().lazy()],
            Default::default(),
        )?
        .collect()?;
        let loader = |ratings: &DataFrame, first_day| {
            let table = self.table(ratings, recipes, first_day)?;
            let rows = InMemDataset::new((0..table.dims()[0] as i32).collect());
            Ok::<_, ModelError>(
                DataLoaderBuilder::new(Rows(table))
                    .batch_size(self.batch.get())
                    .shuffle(self.seed)
                    .build(rows),
            )
        };
        let hits = AccuracyMetric::new();
        let patience = MetricEarlyStoppingStrategy::new(
            &hits,
            Aggregate::Mean,
            Direction::Highest,
            Split::Valid,
            StoppingCondition::NoImprovementSince { n_epochs: patience },
        );
        let result = SupervisedTraining::new(
            directory,
            loader(train, i32::MIN)?,
            loader(&scored_with_history, validation_from)?,
        )
        .metric_train_numeric(LossMetric::new())
        .metric_valid_numeric(LossMetric::new())
        .metric_valid_numeric(hits)
        .early_stopping(patience)
        .num_epochs(self.epochs)
        .summary()
        .launch(Learner::new(
            model,
            AdamWConfig::new()
                .with_weight_decay(self.weight_decay)
                .init(),
            self.learning_rate,
        ));
        result.error.map_or(Ok(result.model), |error| {
            TrainingSnafu {
                message: error.to_string(),
            }
            .fail()
        })
    }

    /// Reads a model written by [`Taste::save`] for a catalogue of `recipes` dishes.
    pub fn load(&self, recipes: usize, path: &Path) -> Result<Taste, ModelError> {
        self.init(recipes, &Device::default())
            .try_load_file(path)
            .context(RecordSnafu { path })
    }
}

/// Picks table rows on the device that already holds the table.
struct Rows(Tensor<2, Int>);

impl Batcher<i32, Next> for Rows {
    fn batch(&self, rows: Vec<i32>, device: &Device) -> Next {
        let picked = Tensor::<1, Int>::from_ints(rows.as_slice(), &self.0.device());
        let rows = self.0.clone().select(0, picked).to_device(device);
        let [_, width] = rows.dims();
        Next {
            liked: rows.clone().narrow(1, 0, 1).squeeze_dim(1),
            histories: rows.narrow(1, 1, width - 1),
        }
    }
}

impl Taste {
    /// Writes the weights.
    pub fn save(&self, path: &Path) -> Result<(), ModelError> {
        self.clone().save_file(path).context(RecordSnafu { path })
    }

    /// Scores every dish for every history, one row per history. All histories go through
    /// the device together, so judging many people costs one pass, not one each.
    pub fn scores(&self, histories: &[Vec<u32>]) -> Result<Vec<Vec<f32>>, ModelError> {
        let [recipes, _] = self.candidates.weight.dims();
        let width = histories.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let padded = |history: &Vec<u32>| {
            let dishes = history.clone().into_iter().map(|dish| dish as i32);
            dishes.pad_using(width, |_| recipes as i32)
        };
        let padded = histories.iter().flat_map(padded).collect_vec();
        let device = self.candidates.weight.device();
        let rows = Tensor::<1, Int>::from_ints(padded.as_slice(), &device);
        let flat = self
            .all(rows.reshape([histories.len(), width]))
            .into_data()
            .try_to_vec::<f32>()
            .context(ReadbackSnafu)?;
        Ok(flat.chunks(recipes).map(<[f32]>::to_vec).collect())
    }

    /// The numbers that answering needs, for `dishes`, which are the ones somebody liked, in order.
    /// The vectors of any other dish are still the random ones training began with.
    pub fn learned(&self, dishes: Vec<u32>, history: usize) -> Result<Learned, ModelError> {
        let rows = dishes.iter().map(|&dish| dish as i32).collect_vec();
        let rows = Tensor::<1, Int>::from_ints(rows.as_slice(), &self.bias.weight.device());
        let of = |vectors: &Embedding| vectors.weight.val().select(0, rows.clone());
        let numbers = |table: Tensor<2>| table.into_data().try_to_vec().context(ReadbackSnafu);
        let (liked, candidates) = (numbers(of(&self.liked))?, numbers(of(&self.candidates))?);
        let bias = numbers(of(&self.bias))?;
        Ok(Learned::new(history, dishes, &liked, &candidates, bias))
    }

    /// Mean vector of each history, padding left out.
    fn people(&self, histories: Tensor<2, Int>) -> Tensor<3> {
        let [rows, _] = self.liked.weight.dims();
        let present = histories
            .clone()
            .not_equal_elem(rows as i32 - 1)
            .float()
            .unsqueeze_dim::<3>(2);
        let total = (self.liked.forward(histories) * present.clone()).sum_dim(1);
        total / present.sum_dim(1).clamp_min(1.0)
    }

    fn all(&self, histories: Tensor<2, Int>) -> Tensor<2> {
        let people = self.people(histories).squeeze_dim::<2>(1);
        people.matmul(self.candidates.weight.val().transpose()) + self.bias.weight.val().transpose()
    }

    /// Ranks the dish each person liked next above the one somebody else in the batch liked next.
    ///
    /// The other dish is as popular as liked dishes are, so telling the two apart takes knowing
    /// the person. How popular a dish is stays as it was counted, in `bias`.
    fn ranking(&self, next: &Next) -> Tensor<1> {
        let people = self.people(next.histories.clone());
        let liked = next.liked.clone().unsqueeze_dim::<2>(1);
        let score = |dishes| (people.clone() * self.candidates.forward(dishes)).sum_dim(2);
        let margin = score(liked.clone()) - score(liked.roll(&[1], &[0]));
        SoftMarginLoss::new().forward(margin.clone(), margin.ones_like(), Reduction::Mean)
    }
}

impl TrainStep for Taste {
    type Input = Next;
    type Output = ClassificationOutput;

    fn step(&self, next: Next) -> TrainOutput<ClassificationOutput> {
        let loss = self.ranking(&next);
        let shown = ClassificationOutput::new(
            loss.clone(),
            loss.clone().unsqueeze_dim(1),
            next.liked.narrow(0, 0, 1),
        );
        TrainOutput::new(self, loss.backward(), shown)
    }
}

impl InferenceStep for Taste {
    type Input = Next;
    type Output = ClassificationOutput;

    /// Counts the dishes that score above the one liked next, so that "accuracy" is the
    /// share of people whose dish is among the first `k`. No scores are sorted.
    fn step(&self, next: Next) -> ClassificationOutput {
        let loss = self.ranking(&next);
        let scores = self.all(next.histories);
        let [people, dishes] = scores.dims();
        let liked = scores
            .clone()
            .gather(1, next.liked.clone().unsqueeze_dim(1));
        let above = scores
            .greater(liked.expand([people, dishes]))
            .int()
            .sum_dim(1);
        let hit = above.lower_elem(self.k as i32).float();
        ClassificationOutput::new(
            loss,
            Tensor::cat(vec![hit.zeros_like().add_scalar(0.5), hit], 1),
            next.liked.ones_like(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_rows_see_only_earlier_liked_dishes() {
        // One person likes dishes 10 to 13 on days 0 to 3; rows from day 2 are scored.
        let ratings = polars::prelude::df![
            "user" => [1u64, 1, 1, 1],
            "recipe" => [10u32, 11, 12, 13],
            "stars" => [5u8, 5, 5, 5],
            "date" => [0i32, 1, 2, 3],
        ]
        .unwrap();
        let config = TasteConfig {
            factors: 4.try_into().unwrap(),
            init_std: 0.1,
            history: 2.try_into().unwrap(),
            epochs: 1,
            patience: 1,
            k: 3.try_into().unwrap(),
            batch: 8.try_into().unwrap(),
            learning_rate: 0.01,
            weight_decay: 0.0,
            seed: 1,
        };
        let rows = config.table(&ratings, 20, 2).unwrap();
        let values = rows.into_data().try_to_vec::<i32>().unwrap();
        // Columns are the dish, then the previous dish, then the one before it.
        assert_eq!(values, vec![12, 11, 10, 13, 12, 11]);
    }
}
