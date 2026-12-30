//! One spelling for every text the knowledge tables and the matcher compare.

use itertools::Itertools;
use polars::prelude::{Expr, IntoColumn};
use rust_stemmers::{Algorithm, Stemmer};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Letters of `text` reduced to lowercase stemmed words separated by single spaces.
///
/// Accents go through Unicode decomposition (NFKD) and the combining marks are dropped. Each
/// word is stemmed by the Snowball English stemmer, so plural and singular, and the other
/// inflections of a word, share one spelling on both sides of every comparison. The result is
/// a key, not a word to show.
pub fn folded(text: &str) -> String {
    folded_keeping(text, "")
}

/// [`folded`] that also keeps the characters of `keep`, so that a caller can mark boundaries the
/// matcher must not cross.
fn folded_keeping(text: &str, keep: &str) -> String {
    let stemmer = Stemmer::create(Algorithm::English);
    text.to_lowercase()
        .nfkd()
        .filter(|letter| !is_combining_mark(*letter))
        .collect::<String>()
        .split(|letter: char| !letter.is_alphabetic() && !keep.contains(letter))
        .filter(|word| !word.is_empty())
        .map(|word| {
            let end = word.find(|letter| keep.contains(letter));
            let (letters, kept) = word.split_at(end.unwrap_or(word.len()));
            format!("{}{kept}", stemmer.stem(letters))
        })
        .join(" ")
}

/// [`folded`] for a column.
pub fn fold(text: Expr) -> Expr {
    fold_keeping(text, "")
}

/// [`fold`] that also keeps the characters of `keep`.
pub fn fold_keeping(text: Expr, keep: &'static str) -> Expr {
    text.map(
        move |column| {
            Ok(column
                .str()?
                .apply_into_string_amortized(|text, out| {
                    out.push_str(&folded_keeping(text, keep));
                })
                .into_column())
        },
        |_, field| Ok(field.clone()),
    )
}
