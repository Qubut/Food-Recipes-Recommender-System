# tests

```sh
cargo test --workspace                  # everything that needs no server
cargo test --release -- --ignored       # also what needs the full dataset
```

[`fixtures/recipes.csv`](fixtures/recipes.csv) holds 144 real recipes. [`fixture.rs`](app/fixture.rs) invents ratings for them and trains a small model.

Read [Tests](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Tests) in the wiki, also for what to do when an allergy or a diet gives a wrong result.
