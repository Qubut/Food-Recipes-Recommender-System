[Home](../../README.md) / [crates](../README.md) / **scoring**

# scoring

Turns "how well does this dish suit me" into points. Proved with [Verus](../README.md#how-the-proofs-work).

## One wish

A `Wish` has a weight, the amount by which a dish misses it, and the room to miss it. A dish that does not miss earns the whole weight. From there the points fall evenly, down to nothing at the edge of the room.

> Tonight's dinner should have 650 kcal. A dish with 600 kcal misses by 50 out of a room of 650, so it earns 92 % of the weight. A 196 kcal sweet earns 30 %.

There are three ways to build one: `near` a target, as `low` as possible, or as `most` as possible.

## Five goals

Every dish gets a share for nutrition, effort, fridge, taste and novelty, and every person has a weight for each. The dish that misses the fewest points is the best. Novelty is left out of the first score and used when the [list is picked](../ordering/README.md), because it depends on the other dishes too.

## What is proved

- Missing a wish by less never earns less, and nothing earns more than its weight.
- A dish that is at least as good in every goal never misses more points.
- Missing fewer points and earning more points are the same thing, so there is one order and not two.
