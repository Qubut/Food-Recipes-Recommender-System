# eval

Compares the models on what people liked later.

- [`evaluation.rs`](evaluation.rs): the split by time, the groups of people and the metrics
- [`benchmark.rs`](benchmark.rs): the methods compared

```sh
evaluate             # judged on the validation period, for choosing settings
evaluate --on test   # judged on the test period, for the final numbers
```

Read [Evaluation](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Evaluation) in the wiki, with the results.
