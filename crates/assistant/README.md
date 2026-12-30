[Home](../../README.md) / [crates](../README.md) / **assistant**

# assistant

Answers requests. It holds the catalogue of dishes, runs the pipeline over it and writes the result for a person. All of it is one value that is loaded from one file.

```rust
let assistant = Assistant::from_bytes(&std::fs::read("artifacts/assistant.bin")?)?;
let answer = assistant.answer(&request)?;   // three dishes with reasons
let plan = assistant.plan(&request)?;       // dishes that share ingredients, and the shopping list
let trace = assistant.trace(&request)?;     // how many dishes each stage left, and which rule removed how many
```

## The stages

**Retrieval** ([`retrieval.rs`](src/retrieval.rs)) works out for every dish what a portion costs in energy and time, and how well it does on each goal. Nothing here depends on ratings, so the result is reused when the same request is ranked again.

**Filtering** ([`pipeline.rs`](src/pipeline.rs)) keeps the dishes that the [`filtering`](../filtering/README.md) crate permits. No later stage can bring a dish back.

**Scoring** ([`pipeline.rs`](src/pipeline.rs)) rates each dish on five goals and keeps the best 60:

| Goal | Best when |
| --- | --- |
| Taste | It is like what you liked. Similar ingredients decide until you liked three dishes, then the [trained model](../../src/models/README.md#the-taste-model) |
| Nutrition | Its energy, protein, carbohydrates and fat are close to this meal's share of the day |
| Effort | It takes little time and few steps |
| Fridge | It uses food that would spoil, and leaves little to buy. Both are needed |
| Novelty | It is unlike what you ate lately. This fades: a dish from a week ago counts half |

A food on its last day counts ten times as much as one that keeps ten more days. A dish that rescues such food is not held back for being familiar, so yesterday's dish can come back when the rest of the chicken has to go.

**Ordering** ([`pipeline.rs`](src/pipeline.rs)) picks three from the 60 with the [`ordering`](../ordering/README.md) crate, so that they differ.

**Relaxation** ([`relaxation.rs`](src/relaxation.rs)) runs only when nothing is left. It first looks for dishes that one swapped ingredient makes possible. If there are none, it offers the dishes that exceed the time or energy by the least. An allergy or a diet is never relaxed.

## The rest

| File | Owns |
| --- | --- |
| [`domain.rs`](src/domain.rs) | The request, with types that cannot hold a negative weight or six stars |
| [`api.rs`](src/api.rs) | The answers. The [site](../../site/README.md) generates its client from these types |
| [`catalogue.rs`](src/catalogue.rs) | The dishes. Ingredients and sets of food classes are stored once and named by number |
| [`meals.rs`](src/meals.rs) | How the day's energy is divided over the meals |
| [`taste.rs`](src/taste.rs) | The trained model as plain numbers, without the training library |
| [`content.rs`](src/content.rs) | Likeness of dishes by their ingredients |
| [`explain.rs`](src/explain.rs) | The sentence that comes with each dish. It names only what was computed for this request |
| [`plan.rs`](src/plan.rs) | The shopping plan. Each pick prefers dishes whose missing ingredients are already on the list |
| [`limits.rs`](src/limits.rs) | Diets and allergies as the profile page shows them |
| [`likes.rs`](src/likes.rs) | Who liked which dish, for "people who liked X also liked this" |

Settings are `[pipeline]`, `[assistant]`, `[meals]` and `[defaults]` in [`settings.toml`](../../settings.toml).
