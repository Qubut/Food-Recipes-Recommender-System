# site

The pages of the app, an [Astro](https://astro.build) app on its own Cloudflare Worker.

```sh
site                          # inside devenv: generate the API client and build the pages
npm --prefix site run check   # type check
```

`src/client/` is generated from [`openapi.json`](openapi.json) and never edited. Read [The pages](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-pages) in the wiki.
