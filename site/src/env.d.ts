/// <reference types="astro/client" />

declare module "cloudflare:workers" {
  export const env: { API: { fetch: typeof fetch } };
}

declare namespace App {
  interface Locals {
    api: import("./client").Recommender;
    visitor: import("./lib/visitor").Visitor;
    asked: import("astro/zod").output<typeof import("./lib/visitor").zAsked>;
    /** Where the visitor is, as Cloudflare places their address. */
    timeZone: string;
    /** One sentence on what the last form did, or why it was refused. */
    notice?: string;
  }
}
