// @ts-check
import cloudflare from "@astrojs/cloudflare";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig, envField, fontProviders } from "astro/config";

/** The GitHub Pages site that shows this one in a frame. No other site may. */
const HOME = "https://qubut.github.io";

export default defineConfig({
  output: "server",
  adapter: cloudflare({ imageService: "passthrough" }),
  // Cloudflare stores a thousand sessions a day for free, so what a guest enters stays in their own cookies.
  session: false,
  env: {
    schema: {
      /** Address of the pictures, with `{part}` where the number of the part goes. */
      PUBLIC_PHOTOS: envField.string({ context: "server", access: "public", includes: "{part}" }),
      PUBLIC_HOME: envField.string({ context: "client", access: "public", default: HOME }),
    },
  },
  fonts: [
    {
      provider: fontProviders.local(),
      name: "Fraunces",
      cssVariable: "--font-fraunces",
      fallbacks: ["Georgia", "serif"],
      options: { variants: [{ src: ["./src/styles/fonts/Fraunces.woff2"], weight: "100 900", style: "normal" }] },
    },
  ],
  // A page is made ready while the pointer rests on its link, or on the press in a browser that cannot do that.
  // Every change loads a new page, so none that is ready is outdated.
  prefetch: { defaultStrategy: "tap" },
  experimental: { clientPrerender: true },
  security: {
    csp: {
      directives: ["default-src 'self'", "base-uri 'self'", "form-action 'self'", `frame-ancestors ${HOME}`],
      // Each pane carries its temperature in a style attribute.
      styleDirective: { resources: ["'self'", { resource: "'unsafe-inline'", kind: "attribute" }] },
    },
  },
  vite: { plugins: [tailwindcss()] },
});
