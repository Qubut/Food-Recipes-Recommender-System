[Home](../../README.md) / [crates](../README.md) / **filtering**

# filtering

Decides which dishes a person never sees. Proved with [Verus](../README.md#how-the-proofs-work).

## From a dish to a verdict

A dish holds each of 22 food classes, such as `dairy`, `pork` or `peanut`, **surely**, **possibly** or **not at all**. "Possibly" means that only some products of an ingredient hold it, like dairy in margarine.

A limit turns that into one of three verdicts:

| | Holds it surely | Possibly | Not |
| --- | --- | --- | --- |
| **Allergy** to the class | Removed | Removed | Allowed |
| **Diet** that forbids the class | Removed | Check the label | Allowed |
| **Diet** where the source decides, such as gelatin | Check the label | Check the label | Allowed |

Kosher also forbids two classes *together*: meat with dairy.

When several limits apply, the strictest verdict wins. A dish with an ingredient nobody knows is removed by every limit.

## Diets

| Diet | Consists of |
| --- | --- |
| Kosher | Its own rules |
| Vegetarian | Kosher rules, and no meat, fish, gelatin or crickets |
| Vegan | Vegetarian rules, and no dairy, egg or honey |
| Halal | Its own rules |

Vegetarian builds on kosher only to avoid repeating the list of animals; the profile page never shows it that way. The [source of every halal and kosher rule](../../docs/diets.md) is documented.

Allergies are gluten, dairy, egg, fish, shellfish, peanut, tree nut, soy and sesame.

## Other rules

Besides limits, a dish is removed when it exceeds the energy left or the time allowed, when you rated it badly, when its kind does not suit the meal, or when you asked for something quicker and it is not. Energy and time can be relaxed later. The rest cannot. A recipe that gives no time never passes a time limit.

## What is proved

- A dish stays exactly when no limit forbids it and every rule permits it.
- Choosing more limits never allows a dish that fewer limits removed.
- Every limit removes a dish with unknown ingredients.
- If one diet includes another, the included one never removes a dish on its own. The profile page uses this to tick and lock the included choices.
- A dish within the budget exceeds it by nothing, and only budget rules can be relaxed.

## Adding a diet

1. Add it to `Diet` and write its rules as a constant in [`lib.rs`](src/lib.rs). Reuse another diet in `chosen` and `generators_of` where it includes one.
2. Run `prove filtering`.
3. Add foods it must remove and foods it must keep to [`tests/rules.rs`](../../tests/rules.rs).
4. Give the sources in [`docs/diets.md`](../../docs/diets.md).

The names used by the tables, the API and the profile page are in [`names.rs`](src/names.rs).
