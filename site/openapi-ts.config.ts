import { defineConfig } from "@hey-api/openapi-ts";

/** The recommender's types, calls and form schemas, all generated from its API document. */
export default defineConfig({
  input: "./openapi.json",
  output: "src/client",
  plugins: [
    { name: "@hey-api/client-fetch", throwOnError: true },
    "@hey-api/typescript",
    { name: "@hey-api/sdk", operations: { strategy: "single", containerName: "Recommender" } },
    { name: "zod", requests: false, responses: false },
  ],
});
