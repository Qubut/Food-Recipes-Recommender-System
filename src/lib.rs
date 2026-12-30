//! Everything that happens before a request: preparing the data, training, judging the result and
//! packing it into the one file from which the `assistant` crate answers.
//!
//! `hub` fetches the dataset and the trained model. `data` prepares the recipe and rating tables,
//! `models` learns from them and `eval` judges what was learned. `rules` reads what the texts of a
//! dish say about it, `foods` knows how long food keeps, and `pack` puts all of it into that file.
//! `settings` holds every configured value.

pub mod data;
pub mod eval;
pub mod foods;
pub mod hub;
pub mod models;
pub mod pack;
pub mod rules;
pub mod settings;
