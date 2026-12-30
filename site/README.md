# site

The pages of the app, an [Astro](https://astro.build) app on its own Cloudflare Worker.

```sh
site                          # inside devenv: generate the API client and build the pages
npm --prefix site run check   # type check
```

`src/client/` is generated from [`openapi.json`](openapi.json) and never edited. [`home/`](home/index.html) is the page on GitHub Pages that shows the app at [its public address](https://qubut.github.io/Food-Recipes-Recommender-System/). Read [The pages](https://github.com/Qubut/Food-Recipes-Recommender-System/wiki/The-pages) in the wiki.
