import { ActionError } from "astro:actions";
import type { AstroCookies } from "astro";
import { z } from "astro/zod";
import { zPreferences } from "../client/zod.gen";

/** JSON short enough for a cookie: a browser drops a longer one without a word. */
const zText = z.string().refine((text) => encodeURIComponent(text).length <= 4000, "This browser cannot keep more.");

/** The pages also run in a frame on another site. `partitioned` lets the browser keep a cookie there, for that site alone. */
const HERE = { path: "/", httpOnly: true, secure: true, sameSite: "none", partitioned: true } as const;

/** A value kept in the visitor's browser: for `maxAge` seconds, or until the browser is closed. */
function kept<S extends z.ZodType>(name: string, shape: S, maxAge?: number) {
  const json = z.codec(zText, shape, {
    decode: (text, context) => {
      try {
        return JSON.parse(text);
      } catch {
        context.issues.push({ code: "invalid_format", format: "json", input: text });
        return z.NEVER;
      }
    },
    encode: (value) => JSON.stringify(value),
  });
  return {
    /** One that is missing or does not have the expected shape counts as absent. */
    read: (cookies: AstroCookies) => json.safeDecode(cookies.get(name)?.value ?? "").data,
    write(cookies: AstroCookies, value: z.output<S>) {
      const { data, error } = json.safeEncode(value);
      if (error) throw new ActionError({ code: "CONTENT_TOO_LARGE", message: error.issues[0]?.message });
      cookies.set(name, data, { ...HERE, maxAge });
    },
    remove: (cookies: AstroCookies) => cookies.delete(name, HERE),
  };
}

/** What a visitor without an account prefers. */
export const guest = kept("guest", zPreferences);

/** The shopping list stays in this browser, with or without an account. */
export const shopping = kept("shopping", z.array(z.string()), 365 * 24 * 60 * 60);

/** What the last form did, for the page that follows it. */
export const notice = kept("notice", z.string(), 60);
