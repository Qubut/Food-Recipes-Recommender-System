//! The assistant answers a request with dishes, a reason for each and a shopping plan.
//!
//! Everything it reads is one value, built ahead of time and stored as one file, so answering
//! needs neither the tables nor the training library, and starting costs only reading the file.

pub mod api;
pub mod catalogue;
pub mod content;
pub mod domain;
pub mod likes;
pub mod limits;
pub mod meals;
pub mod pipeline;
pub mod relaxation;
pub mod retrieval;
pub mod taste;
