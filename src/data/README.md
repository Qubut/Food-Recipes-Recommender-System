# data

Turns the raw dataset into one table of dishes and one of ratings. `prepare` stops when a row makes no sense.

- [`serving.rs`](serving.rs): how heavy a serving is
- [`kind.rs`](kind.rs): whether a dish is a dinner, a dessert, a drink and so on
- [`courses.rs`](courses.rs): what people on food.com call a dinner, used to train the former
- [`mentions.rs`](mentions.rs): what foods hold according to the products that carry their name

Read [Cleaning the data](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Cleaning-the-data) in the wiki.
