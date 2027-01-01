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
  # Fetches the recipes of food.com.
  foodCom = ''
    set -euo pipefail
    cd "$DEVENV_ROOT"
    mkdir -p artifacts/raw
    curl --fail --location --output artifacts/raw/food-com.parquet \
      https://huggingface.co/datasets/everyinfra/food-com-recipes-user-reviews/resolve/a4a0936ff5ecfa3146610c679421587280a99ca2/data/RAW_recipes.parquet
  '';
  # Draws the pages, lets `pack` write the assistant, and runs both with the pictures.
  run = pack: ''
    set -euo pipefail
    photos
    PUBLIC_PHOTOS="http://127.0.0.1:8081/{part}" site
    cd "$DEVENV_ROOT"
    ${pack}
    miniserve --interfaces 127.0.0.1 --port 8081 artifacts/photos &
    trap 'kill $!' EXIT
    cd crates/service
    wrangler d1 migrations apply DB --local
    wrangler dev --config ../../site/dist/server/wrangler.json --config wrangler.toml \
      --persist-to .wrangler/state --ip 127.0.0.1 --port 8080
  '';
  # The Worker carries the assistant in its own file, so it does not compile without one.
  sample = "BURN_DEVICE=flex cargo run --quiet --example sample";
in
{
  imports = [ ./nix/verus.nix ];

  cachix.enable = false;
  dotenv.disableHint = true;

  languages.rust = {
    enable = true;
    channel = "stable";
    # The recommender also runs as WebAssembly.
    targets = [ "wasm32-unknown-unknown" ];
  };

  languages.javascript = {
    enable = true;
    directory = "site";
    package = pkgs.nodejs_22;
    npm.enable = true;
    npm.install.enable = true;
  };

  env = {
    # Wrangler reports its usage to Cloudflare unless told not to.
    WRANGLER_SEND_METRICS = "false";
  } // lib.optionalAttrs pkgs.stdenv.isLinux {
    # Burn reaches the GPU through Vulkan. On macOS it uses Metal, which is part of the system.
    LD_LIBRARY_PATH = lib.makeLibraryPath [ pkgs.vulkan-loader ];
  };

  packages = [
    pkgs.miniserve
    pkgs.sqlite
    pkgs.unzip
    # This nixpkgs revision builds it without the zstd library it asks for.
    (pkgs.worker-build.overrideAttrs (old: {
      buildInputs = (old.buildInputs or [ ]) ++ [ pkgs.zstd ];
    }))
  ];

  scripts = {
    download = {
      description = "fetch the dataset and the trained models from Hugging Face";
      exec = ''cd "$DEVENV_ROOT" && cargo run --release --quiet -- download'';
    };
    upload = {
      description = "publish the dataset and the trained models on Hugging Face; HF_TOKEN holds the access token";
      exec = ''cd "$DEVENV_ROOT" && cargo run --release --quiet -- upload'';
    };
    match-recipes = {
      description = "find the ratings of each recipe again, by comparing the texts of both sources";
      exec = "${unpack} cargo run --release --quiet -- match";
    };
    label-courses = {
      description = "label the recipes of food.com with what each is served as";
      exec = "${foodCom} cargo run --release --quiet -- courses";
    };
    read-foods = {
      description = "find what foods hold in products and food data; fetches 8 GB";
      exec = ''
        ${foodCom}
        curl --fail --location --output artifacts/raw/open-food-facts.parquet \
          https://huggingface.co/datasets/openfoodfacts/product-database/resolve/f8194242117b5fced464112006add3e611a1cd7b/food.parquet
        curl --fail --location --output artifacts/raw/usda.zip \
          https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_sr_legacy_food_csv_2018-04.zip
        unzip -p artifacts/raw/usda.zip '*/food.csv' > artifacts/raw/usda-foods.csv
        cargo run --release --quiet -- mentions
      '';
    };
    experiment = {
      description = "run one experiment, such as month or attack";
      exec = ''cd "$DEVENV_ROOT" && cargo run --release --quiet -p experiments -- "$@"'';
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
    site = {
      description = "generate the API client and build the web client";
      exec = ''
        set -euo pipefail
        cd "$DEVENV_ROOT"
        cargo run --quiet -p service --example openapi > site/openapi.json
        npm --prefix site run build
      '';
    };
    photos = {
      description = "spread the pictures over three folders, each small enough for one free Worker";
      exec = ''
        set -euo pipefail
        mkdir -p "$DEVENV_ROOT"/artifacts/images/{dishes,ingredients}
        cd "$DEVENV_ROOT/artifacts"
        rm -rf photos
        mkdir -p photos/{0,1,2}
        for part in 0 1 2; do
          find images/dishes -name '*.webp' -printf '%f\n' | awk -F. -v part="$part" '$1 % 3 == part' |
            sed 's|^|images/dishes/|' | xargs --no-run-if-empty cp --link --target-directory="photos/$part"
          printf '/*\n  Cache-Control: public, max-age=31536000, immutable\n' > "photos/$part/_headers"
        done
        cp --link --recursive images/ingredients photos/0/
      '';
    };
    demo = {
      description = "build everything, then run the site and the recommender on http://127.0.0.1:8080";
      exec = run "cargo run --release --quiet -- pack";
    };
    demo-sample = {
      description = "the same with the recipes of the tests, for a machine without the full data";
      exec = run sample;
    };
    publish = {
      description = "put the pictures, the recommender and the pages on Cloudflare; SUBDOMAIN names the account's workers.dev";
      exec = ''
        set -euo pipefail
        photos="https://food-photos-{part}.''${SUBDOMAIN:?the part of the workers.dev address before .workers.dev}.workers.dev"
        photos
        PUBLIC_PHOTOS="$photos" site
        cd "$DEVENV_ROOT"
        cargo run --release --quiet -- pack
        for part in 0 1 2; do
          wrangler deploy --name "food-photos-$part" --assets "artifacts/photos/$part" --compatibility-date 2026-05-01 "$@"
        done
        cd crates/service
        [[ " $* " == *" --dry-run "* ]] || wrangler d1 migrations apply DB --remote
        wrangler deploy "$@"
        wrangler deploy --config ../../site/dist/server/wrangler.json "$@"
      '';
    };
    check-service = {
      description = "run the HTTP tests against both Workers with an empty database";
      exec = ''
        set -euo pipefail
        cd "$DEVENV_ROOT"
        [ -f artifacts/assistant.bin ] || ${sample}
        PUBLIC_PHOTOS="http://127.0.0.1:8081/{part}" site
        cd crates/service
        export SITE=http://127.0.0.1:8787 PAGES=http://127.0.0.1:8788 STORE="$(mktemp -d)"
        wrangler d1 migrations apply DB --local --persist-to "$STORE"
        serve() { exec wrangler dev "$@" --persist-to "$STORE" --show-interactive-dev-session=false; }
        serve --port 8787 --inspector-port 9331 > "$STORE/api.log" 2>&1 &
        serve --port 8788 --inspector-port 9332 --config ../../site/dist/server/wrangler.json > "$STORE/pages.log" 2>&1 &
        trap 'kill $(jobs -p); wait; rm -rf "$STORE"' EXIT
        timeout 600 sh -c 'until curl -sf -o /dev/null "$SITE/api/limits" && curl -sf -o /dev/null "$PAGES/limits"; do sleep 0.5; done' ||
          { cat "$STORE"/*.log; exit 1; }
        cargo test --test http -- --ignored --test-threads=1
      '';
    };
    verify = {
      description = "format, lint, test and prove everything";
      exec = ''
        set -euo pipefail
        cd "$DEVENV_ROOT"
        [ -f artifacts/assistant.bin ] || ${sample}
        cargo fmt --all --check
        cargo clippy --workspace --all-targets -- -D warnings
        cargo clippy -p service --target wasm32-unknown-unknown -- -D warnings
        BURN_DEVICE=flex cargo test --workspace
        check-service
        prove
      '';
    };
  };
}
