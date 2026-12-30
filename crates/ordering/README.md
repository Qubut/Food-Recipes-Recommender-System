[Home](../../README.md) / [crates](../README.md) / **ordering**

# ordering

Picks the list from the best-scored dishes. Proved with [Verus](../README.md#how-the-proofs-work).

The three best dishes by score are often three versions of the same one. So the list is picked in rounds:

1. The best dish left is picked.
2. Every other dish gets a penalty for resembling it. The more alike, the higher the penalty, and the weight for novelty scales it. The closest pick counts, so resembling two earlier picks costs no more than resembling the nearer one.
3. The rest is ranked again, and the next round starts.

This is the idea of [maximal marginal relevance](https://dl.acm.org/doi/10.1145/290941.291025). With the novelty weight at zero, the list is simply the best three.

## What is proved

- The list has the length asked for, or holds the whole pool when that is shorter.
- It contains only dishes of the pool, each once.
- Every round is ranked, so every pick is the best one left.

The crate does not know what a dish is. The caller gives numbers, points and a function that says what resembling a dish costs.
