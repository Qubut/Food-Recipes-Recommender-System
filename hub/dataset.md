---
pretty_name: Food recipes and ratings
license: unknown
viewer: false
language:
  - en
size_categories:
  - 1M<n<10M
tags:
  - recommender-systems
  - collaborative-filtering
  - recipes
  - food
  - sqlite
---

# Food recipes and ratings

58,424 recipes and 3.8 million star ratings in one SQLite file, `recipes.sqlite` (218 MB). [What to eat](https://github.com/Qubut/Food-Recipes-Recommender-System), a food recommender, learns from it.

| Table | Rows | Content |
| --- | --- | --- |
| `recipes` | 58,424 | Texts, ingredients, directions, duration, and nutrition per 100 g |
| `crawled_recipes` | 49,698 | Name, directions, and nutrition per serving of the dishes that were rated |
| `ratings` | 3,794,003 | User number, recipe, one to five stars, and the day |

[The wiki](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-dataset) explains every column.

## Use

In a clone of the project, `download` fetches this file and the [trained model](https://huggingface.co/Qubut/food-taste-model). To look at the file on its own:

```sh
curl -LO https://huggingface.co/datasets/Qubut/food-recipes-and-ratings/resolve/main/recipes.sqlite
sqlite3 recipes.sqlite "select recipe_name, avg_rating from recipes limit 5"
```

`recipes` and `crawled_recipes` come from the same portal but share no key. The project matches them by the meaning of their texts and keeps the result in [`matches.csv`](https://github.com/Qubut/Food-Recipes-Recommender-System/blob/main/tables/matches.csv).

## Sources and rights

- `recipes` was given out in a university course on recommender systems. The recipes come from [allrecipes.com](https://www.allrecipes.com) and belong to their authors.
- `crawled_recipes` and `ratings` come from [foodRecSys-V1](https://www.kaggle.com/datasets/elisaxxygao/foodrecsysv1), a crawl of the same portal that its authors published on Kaggle without a licence.

No licence is known for either source, so ask the authors before you use the data for more than study. Review texts, links to profiles and pictures were left out, and people appear only as numbers.

## Limits

- People mostly rate what they liked: 2.6 million of the ratings have five stars.
- 62 % of the people gave a single rating.
