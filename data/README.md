# data

`recipes.sqlite` holds 58,424 recipes and 3.8 million ratings. It is 218 MB and stored with [Git LFS](https://git-lfs.com). If the file on your disk is only a few lines of text, run `git lfs pull`.

```sh
sqlite3 data/recipes.sqlite "select recipe_name, avg_rating from recipes limit 5"
```

## Sources

- `recipes` was given out in a university course on recommender systems. The recipes come from [allrecipes.com](https://www.allrecipes.com) and belong to their authors.
- `crawled_recipes` and `ratings` come from [foodRecSys-V1](https://www.kaggle.com/datasets/elisaxxygao/foodrecsysv1), a crawl of the same portal that its authors published on Kaggle without a licence.

Review texts, links to profiles and pictures were left out. Read [The dataset](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-dataset) in the wiki for every column.
