# tables

What the recommender knows about food. A wrong row can show somebody a dish they are allergic to, so every correction is reviewed together with a line in [`tests/app/rules.rs`](../tests/app/rules.rs).

- `foods.csv`: one ingredient per row, with corrections to what it holds and how long it keeps
- `foodportions.csv`: the units a food is counted in, such as the clove of garlic
- `ingredients.csv`: the plain name of an ingredient
- `classes/`: which food classes a phrase holds
- `mentions.csv`: what the foods hold that the class tables miss, written by `read-foods`
- `foodkeeper.csv`: how long a food keeps
- `dish-categories.csv`, `courses.parquet`: what a dish is served as
- `matches.csv`: which recipe is which in the two sources

Read [The food tables](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-food-tables) in the wiki for every column, and how to [correct a mistake](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-food-tables#correcting-a-mistake).

## Licences

- **FoodOn** is published under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) by the [FoodOn consortium](https://foodon.org).
- **USDA FoodData Central** and **FoodKeeper** are works of the US government in the public domain. The FoodKeeper file was taken from [jelera/food-shelflife-db](https://github.com/jelera/food-shelflife-db) (MIT).
- **Open Food Facts** is published under the [Open Database License](https://opendatacommons.org/licenses/odbl/1-0/). The two class tables and `mentions.csv` are derived from it and are shared under the same licence.
- **food.com** recipes come from [everyinfra/food-com-recipes-user-reviews](https://huggingface.co/datasets/everyinfra/food-com-recipes-user-reviews), published under CC BY 4.0.
- **Dish categories** come from [Shengtao/recipe](https://huggingface.co/datasets/Shengtao/recipe), published under the MIT licence.
- `foods.csv` and `ingredients.csv` were written for this project.
