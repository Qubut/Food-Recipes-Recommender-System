# src

Everything that happens before a request: preparing the data, training, evaluating, and packing the result into one file.

- [`data`](data): cleans and joins recipes and ratings
- [`models`](models): the taste model, the baselines, and the matching of recipes
- [`eval`](eval): compares the models on later ratings
- [`rules.rs`](rules.rs), [`foods.rs`](foods.rs): what is known about food
- [`pack.rs`](pack.rs): writes the file the app answers from

Read [From the dataset to the app](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/From-the-dataset-to-the-app) in the wiki.
