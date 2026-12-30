# models

Everything that is learned or counted from recipes and ratings.

- [`taste.rs`](taste.rs): the taste model, matrix factorisation trained with BPR
- [`content.rs`](content.rs): similarity by ingredients
- [`baselines.rs`](baselines.rs): most popular and item kNN, which the taste model has to beat
- [`matching.rs`](matching.rs): finds the same recipe in two sources by text embeddings
- [`likes.rs`](likes.rs), [`sparse.rs`](sparse.rs): shared by the others

Settings are under `[methods]` and `[matching]` in [`settings.toml`](../../settings.toml).

Read [Models](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Models) in the wiki, which also explains how to [add one](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Models#adding-a-model).
