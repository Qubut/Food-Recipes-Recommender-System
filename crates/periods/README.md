[Home](../../README.md) / [crates](../README.md) / **periods**

# periods

Assigns the day of a rating to training, validation or test, by two cut dates that are the same for everybody. Proved with [Verus](../README.md#how-the-proofs-work).

It is one small function, and a mistake in it would make every number of the [evaluation](../../src/eval/README.md) worthless without anybody noticing. So the proof states what matters: no rating a method learned from is as late as one it is judged on.
