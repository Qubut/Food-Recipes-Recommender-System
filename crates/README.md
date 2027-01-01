# crates

The part of the program that answers a request, natively or as WebAssembly in a Cloudflare Worker.

- [`assistant`](assistant): runs the stages, writes the reasons and plans the shopping
- [`filtering`](filtering), [`scoring`](scoring), [`ordering`](ordering), [`periods`](periods): the decisions, proved with Verus
- [`ingredients`](ingredients): finds food classes in a recipe text
- [`service`](service): the JSON API and accounts
- [`experiments`](experiments): measures the finished recommender, and is not part of the app

`prove` checks the proofs. Read [How it is built](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/How-it-is-built) in the wiki.
