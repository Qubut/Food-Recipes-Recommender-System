<h1 align="center">What to eat</h1>

<p align="center">A food recommender for every meal, and for snacks, desserts and drinks, starting from what is in your fridge.</p>

<h3 align="center"><a href="https://qubut.github.io/Food-Recipes-Recommender-System/"><img alt="" src="site/home/icon.svg" width="32" align="absmiddle"> Open the app</a></h3>

<p align="center">
  <a href="https://github.com/Qubut/Food-Recipes-Recommender-System/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Qubut/Food-Recipes-Recommender-System/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024-b7410e?logo=rust">
  <img alt="Verified with Verus" src="https://img.shields.io/badge/verified%20with-Verus-2f6f4f?logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0iI2ZmZiI%2BPHBhdGggZD0iTTEyIDAgMiA0djdjMCA2IDQuMyAxMS4zMDAgMTAgMTMgNS43MDAtMS43MDAgMTAtNyAxMC0xM1Y0em0tMS41MDAgMTctNC41MDAtNC41MDAgMi0yIDIuNTAwIDIuNTAwIDUuNTAwLTUuNTAwIDIgMnoiLz48L3N2Zz4%3D">
  <img alt="Astro 7" src="https://img.shields.io/badge/Astro-7-ff5d01?logo=astro&logoColor=white">
  <a href="https://huggingface.co/datasets/Qubut/food-recipes-and-ratings"><img alt="Dataset on Hugging Face" src="https://img.shields.io/badge/Hugging%20Face-dataset-ffd21e?logo=huggingface"></a>
  <a href="https://huggingface.co/Qubut/food-taste-model"><img alt="Trained model on Hugging Face" src="https://img.shields.io/badge/Hugging%20Face-model-ffd21e?logo=huggingface"></a>
</p>

<p align="center">
  Runs on<br>
  <a href="#linux"><img alt="Linux" src="https://img.shields.io/badge/Linux-333333?logo=linux&logoColor=white"></a>
  <a href="#macos"><img alt="macOS" src="https://img.shields.io/badge/macOS-333333?logo=apple&logoColor=white"></a>
  <a href="#windows"><img alt="Windows" src="https://img.shields.io/badge/Windows-0078d4?logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0iI2ZmZiI%2BPHBhdGggZD0iTTAgMGgxMS40djExLjRIMHpNMTIuNiAwSDI0djExLjRIMTIuNnpNMCAxMi42aDExLjRWMjRIMHpNMTIuNiAxMi42SDI0VjI0SDEyLjZ6Ii8%2BPC9zdmc%2B"></a>
</p>

<p align="center">
  <a href="#installation">Installation</a> ·
  <a href="#usage">Usage</a> ·
  <a href="#documentation">Documentation</a> ·
  <a href="#development">Development</a> ·
  <a href="#credits">Credits</a>
</p>

<a href="https://qubut.github.io/Food-Recipes-Recommender-System/"><img alt="The fridge page with a suggested dish" src="docs/fridge.png"></a>

## Features

- 🥕 **Uses what you have.** Dishes are ranked by how much of your fridge they use, and food that spoils soon goes first.
- 🛒 **Plans the shopping.** Three dishes that share ingredients, with one shopping list for all of them.
- 🥜 **Respects allergies and diets.** Nine allergies, vegetarian, vegan, halal and kosher. They are never loosened.
- ⚖️ **Follows your day.** Each meal gets a share of the day's energy, and a logged lunch changes the dinner.
- 💬 **Says why.** Every dish comes with one sentence of reason.
- ✅ **Proved.** The code that decides which dishes may be shown is verified with [Verus](https://github.com/verus-lang/verus).

> [!WARNING]
> Recipes leave things out, and no doctor or certifier has reviewed the food tables. Do not rely on this app for a serious allergy.

## Installation

Install [Nix](https://nixos.org) and [devenv](https://devenv.sh/getting-started/). They bring every other tool in the right version.

### Linux

```sh
sh <(curl -L https://nixos.org/nix/install) --daemon
# open a new terminal
nix-env --install --attr devenv -f https://github.com/NixOS/nixpkgs/tarball/nixpkgs-unstable
```

### macOS

```sh
curl -sSfL https://artifacts.nixos.org/nix-installer | sh -s -- install
# open a new terminal
nix-env --install --attr devenv -f https://github.com/NixOS/nixpkgs/tarball/nixpkgs-unstable
```

### Windows

1. In PowerShell as administrator, install Ubuntu, then restart the computer:

   ```powershell
   wsl --install
   ```

2. Open **Ubuntu** from the Start menu. Run this and all later commands there:

   ```sh
   sh <(curl -L https://nixos.org/nix/install) --no-daemon
   # close Ubuntu and open it again
   nix-env --install --attr devenv -f https://github.com/NixOS/nixpkgs/tarball/nixpkgs-unstable
   ```

## Usage

```sh
git clone https://github.com/Qubut/Food-Recipes-Recommender-System.git
cd Food-Recipes-Recommender-System
devenv shell -- demo-sample
```

Open <http://localhost:8080>. The sample has 144 recipes. The first run compiles everything and takes a while.

For all 58,424 recipes and 3.8 million ratings:

```sh
devenv shell           # open the environment
download               # fetch the dataset and the trained model from Hugging Face
prepare                # join the recipes with their ratings
demo                   # run the app
```

`train` trains the model on your own computer instead.

## Documentation

### Using it

- [Getting started](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Getting-started): the sample, the full dataset, and what to do if something goes wrong
- [Using the app](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Using-the-app): fridge, supermarket, limits and account

### How it works

- [How a dish is chosen](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/How-a-dish-is-chosen): one request, followed from 58,424 recipes down to three
  - [How allergens are found](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/How-allergens-are-found): from "1 cup shredded mozzarella" to dairy
  - [Allergies and diets](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Allergies-and-diets): why the two are treated differently
  - [Points for a dish](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Points-for-a-dish): how taste, time and energy become comparable
  - [A varied list](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/A-varied-list): why the three suggestions differ
- [Models](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Models): how the app learns what people like
- [Evaluation](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Evaluation): how well that works
  - [Past and future ratings](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Past-and-future-ratings): why no method may see the future

### Data

- [The dataset](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-dataset): recipes and ratings, column by column
- [Cleaning the data](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Cleaning-the-data): serving sizes, and which dishes suit which meal
- [The food tables](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-food-tables): what a food holds, how long it keeps, and how to correct a mistake
- [Halal and kosher rules](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Halal-and-kosher-rules): the source of every rule

### Working on the code

- [How it is built](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/How-it-is-built): the parts, and how the proofs work
- [From the dataset to the app](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/From-the-dataset-to-the-app): preparing, training, evaluating, packing
- [The API and accounts](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-API-and-accounts): routes, sessions and deployment
- [The pages](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-pages): what happens when a page opens
- [Tests](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Tests): what is checked, and what to do when an allergy result is wrong

### Reference

- [Commands](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Commands)
- [Glossary](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Glossary)
- [Credits and licences](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Credits-and-licences)

## Development

```sh
devenv shell           # open the environment
verify                 # formatting, lints, tests and proofs
```

Run `verify` before a pull request. If an allergy or a diet gives a wrong result, please [correct the food](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-food-tables#correcting-a-food) or open an issue.

## Credits

- Recipes and dish pictures: [allrecipes.com](https://www.allrecipes.com) and its authors
- Ratings: [foodRecSys-V1](https://www.kaggle.com/datasets/elisaxxygao/foodrecsysv1)
- Everything else: [Credits and licences](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/Credits-and-licences)
