[Home](../README.md) / **crates**

# The recommender

These crates answer a request. They need no tables, no training library and no network, so they run natively and as WebAssembly in a Cloudflare Worker.

```mermaid
flowchart LR
    Q(["request"]) --> A[Retrieval] --> B[Filtering] --> C[Scoring] --> D[Ordering] --> E(["dishes + reasons"])
    B -- nothing left --> F[Relaxation] --> E
```

| Crate | Role | Checked by |
| --- | --- | --- |
| [`assistant`](assistant/README.md) | Runs the stages, writes the reasons, plans the shopping | Tests |
| [`filtering`](filtering/README.md) | Decides which dishes an allergy, a diet or a limit removes | Proofs |
| [`scoring`](scoring/README.md) | Decides how many points a dish gets | Proofs |
| [`ordering`](ordering/README.md) | Picks the list, so that the dishes differ | Proofs |
| [`periods`](periods/README.md) | Splits ratings into past and future for the evaluation | Proofs |
| [`ingredients`](ingredients/README.md) | Reads which food classes a recipe text holds | Tests |
| [`service`](service/README.md) | JSON API and accounts, as a Cloudflare Worker | HTTP tests |

## How the proofs work

Four crates are written for [Verus](https://github.com/verus-lang/verus). It reads ordinary Rust functions with a contract, and proves that the contract holds for every possible input. `requires` is what the caller must provide and `ensures` is what the function promises:

```rust
/// Energy of a portion in whole kilocalories. It rounds up, so rounding never lets a portion
/// pass an energy limit that it exceeds.
pub fn portion_kcal(per_100_g: u32, grams: u32) -> (kcal: u64)
    ensures
        per_100_g * grams <= 100 * kcal < per_100_g * grams + 100,
```

The code that is proved is the code that runs. There is no second copy.

```sh
prove                  # prove all four crates
prove filtering        # prove one
proof-faults scoring   # change the code in small ways and list the changes no proof notices
```

`prove` refuses any statement that is assumed instead of proved. `proof-faults` tests the proofs themselves: a change that goes unnoticed points to a promise nobody wrote down.

The proofs cover the decisions, not the data. A wrong row in a [food table](../tables/README.md) is still wrong.

## Whole numbers

Points, energy and penalties are whole numbers. The same request therefore gives the same order on every machine, and a proof does not have to deal with rounding.
