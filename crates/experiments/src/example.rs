//! The one evening the report follows from the fridge to the table.

use anyhow::Result;
use assistant::api::{Answer, Plan, Trace};
use food_counsellor::pack;
use serde::Serialize;

use crate::lab::Lab;

#[derive(Serialize)]
struct Example {
    answer: Answer,
    plan: Plan,
    trace: Trace,
}

pub fn run(lab: &Lab) -> Result<()> {
    let app = pack::open(&lab.settings.packed)?;
    let request = &lab.config.example;
    let example = Example {
        answer: app.answer(request)?,
        plan: app.plan(request)?,
        trace: app.trace(request)?,
    };
    let file = lab.create("example.json")?;
    Ok(serde_json::to_writer_pretty(file, &example)?)
}
