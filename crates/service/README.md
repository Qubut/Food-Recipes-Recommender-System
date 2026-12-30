# service

The JSON API and the accounts, as a Cloudflare Worker with a D1 database. It has no public address; only the [pages](../../site) call it.

- Routes: [`site/openapi.json`](../../site/openapi.json), generated from the code by `site`
- Database schema: [`migrations`](migrations)
- Tests over HTTP: `check-service`

Read [The API and accounts](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-API-and-accounts) in the wiki, which also covers [deploying](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-API-and-accounts#deploying).
