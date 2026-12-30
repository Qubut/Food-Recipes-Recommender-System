{ pkgs, lib, ... }:

let
  # Writes each table of the database as a file that Polars reads.
  unpack = ''
    set -euo pipefail
    cd "$DEVENV_ROOT"
    mkdir -p artifacts/raw
    for table in recipes crawled_recipes ratings; do
      sqlite3 -readonly -csv -header data/recipes.sqlite "select * from $table" > "artifacts/raw/$table.csv"
    done
  '';
in
{
  imports = [ ./nix/verus.nix ];

  cachix.enable = false;
  dotenv.disableHint = true;

  languages.rust = {
    enable = true;
    channel = "stable";
  };

  env = lib.optionalAttrs pkgs.stdenv.isLinux {
    # Burn reaches the GPU through Vulkan. On macOS it uses Metal, which is part of the system.
    LD_LIBRARY_PATH = lib.makeLibraryPath [ pkgs.vulkan-loader ];
  };

  packages = [
    pkgs.git-lfs
    pkgs.sqlite
  ];

  scripts = {
    match-recipes = {
      description = "find the ratings of each recipe again, by comparing the texts of both sources";
      exec = "${unpack} cargo run --release --quiet -- match";
    };
    prepare = {
      description = "join recipes and ratings into the tables everything reads";
      exec = "${unpack} cargo run --release --quiet -- prepare";
    };
    tune = {
      description = "train until the validation period stops improving";
      exec = ''cd "$DEVENV_ROOT" && cargo run --release --quiet -- tune'';
    };
    train = {
      description = "train the model that is kept";
      exec = ''cd "$DEVENV_ROOT" && cargo run --release --quiet -- train'';
    };
    evaluate = {
      description = "compare the kept model with the simpler methods";
      exec = ''cd "$DEVENV_ROOT" && cargo run --release --quiet -- evaluate "$@"'';
    };
    label-courses = {
      description = "label the recipes of food.com with what each is served as";
      exec = ''
        set -euo pipefail
        cd "$DEVENV_ROOT"
        mkdir -p artifacts/raw
        curl --fail --location --output artifacts/raw/food-com.parquet \
          https://huggingface.co/datasets/everyinfra/food-com-recipes-user-reviews/resolve/a4a0936ff5ecfa3146610c679421587280a99ca2/data/RAW_recipes.parquet
        cargo run --release --quiet -- courses
      '';
    };
  };
}
