# assistant

Answers a request with dishes, a reason for each and a shopping plan. Everything it reads is one value, loaded from one file.

```rust
let assistant = Assistant::from_bytes(&std::fs::read("artifacts/assistant.bin")?)?;
let answer = assistant.answer(&request)?;   // three dishes with reasons
let plan = assistant.plan(&request)?;       // dishes that share ingredients, and the shopping list
let trace = assistant.trace(&request)?;     // how many dishes each stage left
```

Read [How a dish is chosen](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/How-a-dish-is-chosen) in the wiki.
