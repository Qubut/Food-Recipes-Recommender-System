//! Sparse matrices shared by the content and baseline stages.
//!
//! Entries arrive as Polars triplets (row, col, value) and leave as sprs CSR matrices with
//! `u32` indices. Positions are checked before sprs sees them, because sprs panics on a
//! position outside the shape.

use itertools::{Itertools, izip};
use polars::prelude::{
    DataFrame, DataType, Expr, Float32Type, PolarsNumericType, RankMethod, RankOptions, UInt32Type,
    col, lit,
};
use snafu::OptionExt;
use sprs::{CsMatI, TriMatI};

use super::{ModelError, NullSnafu, OutOfRangeSnafu};

/// Row-compressed sparse matrix of `f32` with `u32` indices.
pub type Csr = CsMatI<f32, u32>;

/// The place of each value of `column` among its distinct values, from zero, as a matrix position.
pub fn position(column: &str) -> Expr {
    let dense = RankOptions {
        method: RankMethod::Dense,
        ..Default::default()
    };
    (col(column).rank(dense, None) - lit(1u32)).cast(DataType::UInt32)
}

/// Builds a matrix from a frame with `row`, `col` and `value` columns.
///
/// Repeated positions are summed. Fails on a null or on a position outside `shape`.
pub fn csr(triplets: &DataFrame, shape: (usize, usize)) -> Result<Csr, ModelError> {
    let rows = numbers::<UInt32Type>(triplets, "row")?;
    let cols = numbers::<UInt32Type>(triplets, "col")?;
    let values = numbers::<Float32Type>(triplets, "value")?;
    from_entries(shape, izip!(rows, cols, values).collect())
}

/// Builds a matrix of `shape` from `(row, col, value)` entries; repeated positions are summed.
pub fn from_entries(
    shape: (usize, usize),
    entries: Vec<(u32, u32, f32)>,
) -> Result<Csr, ModelError> {
    let (rows, cols) = shape;
    let outside = |&&(row, col, _): &&(u32, u32, f32)| row as usize >= rows || col as usize >= cols;
    if let Some(&(row, col, _)) = entries.iter().find(outside) {
        return OutOfRangeSnafu {
            row,
            col,
            rows,
            cols,
        }
        .fail();
    }
    let (rows, cols, values) = entries.into_iter().multiunzip();
    Ok(TriMatI::<f32, u32>::from_triplets(shape, rows, cols, values).to_csr())
}

fn numbers<T: PolarsNumericType>(
    triplets: &DataFrame,
    column: &'static str,
) -> Result<Vec<T::Native>, ModelError> {
    triplets
        .column(column)?
        .cast(&T::get_static_dtype())?
        .as_materialized_series()
        .unpack::<T>()?
        .iter()
        .collect::<Option<Vec<_>>>()
        .context(NullSnafu { column })
}
