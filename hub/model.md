---
library_name: burn
license: unknown
datasets:
  - Qubut/food-recipes-and-ratings
tags:
  - burn
  - rust
  - recommender-systems
  - collaborative-filtering
  - matrix-factorization
  - bpr
---

# Food taste model

Scores 58,424 dishes for a person, going by the dishes that person liked. It is the learned part of [What to eat](https://github.com/Qubut/Food-Recipes-Recommender-System), a food recommender written in Rust.

It is matrix factorisation trained with Bayesian personalised ranking ([Rendle et al., 2009](https://arxiv.org/abs/1205.2618)) in [Burn](https://burn.dev). Each dish has 64 numbers as something a person liked and 64 as a candidate. A person is the average of the last 20 dishes they liked, so somebody new needs no training.

| File | Trained on | For |
| --- | --- | --- |
| `taste.bpk` | The first 90 % of the ratings by date | The app, and `evaluate --on test` |
| `taste-tuned.bpk` | The first 80 % | Choosing settings, with `evaluate` |

## Use

In a clone of the project, inside `devenv shell`:

```sh
download    # this model and the dataset
prepare     # join the recipes with their ratings
demo        # run the app
```

The files are in Burn's own format and have no recipe names inside. Column *n* is row *n* of the table that `prepare` writes from the [dataset](https://huggingface.co/datasets/Qubut/food-recipes-and-ratings), so use both together.

## Results

Quality of the three suggestions (NDCG@3) on the last 10 % of the ratings, which nothing was tuned on. At most 20,000 people are judged in each group.

| Method | Five or more earlier ratings | One to four |
| --- | --- | --- |
| **This model** | **0.0128** | **0.0107** |
| Most popular dishes | 0.0117 | 0.0104 |
| Item kNN | 0.0081 | 0.0046 |
| Similar ingredients | 0.0007 | 0.0008 |

The values are low because the task is hard: name three dishes out of 58,424 and hit one that the person liked later. [Evaluation](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Evaluation) explains how it is measured.

## Limits

- With one to four earlier ratings the lead over the most popular dishes is too small to rely on.
- The model stays close to popular dishes and shows few different ones. The app varies its list for that reason.
- It knows nothing about allergies or diets. The app removes those dishes before it asks the model.
- The ratings have no known licence, so ask their authors before you use the model for more than study.
