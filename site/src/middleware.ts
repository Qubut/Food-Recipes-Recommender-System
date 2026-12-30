import { ActionError, getActionContext, isInputError } from "astro:actions";
import { defineMiddleware, sequence } from "astro:middleware";
import { env } from "cloudflare:workers";
import { Recommender } from "./client";
import { createClient } from "./client/client";
import { notice } from "./lib/cookies";
import { visitor, zAsked } from "./lib/visitor";

/** Keeps every page private to its visitor. The rest of the policy is in the configuration of the site. */
const protect = defineMiddleware(async (_, next) => {
  const response = await next();
  response.headers.set("x-content-type-options", "nosniff");
  // The forms read the page they came from; other sites learn nothing.
  response.headers.set("referrer-policy", "same-origin");
  response.headers.set("cache-control", "private, no-store");
  response.headers.set("strict-transport-security", "max-age=31536000");
  return response;
});

/** Connects the request to the recommender as its visitor, and hands the visitor the session it sets. */
const connect = defineMiddleware(async ({ request, clientAddress, cookies, locals, url }, next) => {
  const session: string[] = [];
  const client = createClient({
    baseUrl: "http://api",
    fetch: (input, init) => env.API.fetch(input, init),
    headers: { cookie: request.headers.get("cookie") ?? "", "visitor-address": clientAddress },
    throwOnError: true,
  });
  client.interceptors.error.use(
    (problem, response) =>
      new ActionError({
        code: ActionError.statusToCode(response?.status ?? 500),
        message: (problem as { error?: string }).error ?? "The recommender did not answer. Try again.",
      }),
  );
  client.interceptors.response.use((response) => {
    session.push(...response.headers.getSetCookie());
    return response;
  });
  locals.api = new Recommender({ client });
  locals.visitor = await visitor(locals.api, cookies);
  locals.timeZone = (request as { cf?: { timezone?: string } }).cf?.timezone ?? "UTC";
  locals.asked = zAsked.parse(Object.fromEntries(url.searchParams));
  locals.notice = notice.read(cookies);
  if (locals.notice) notice.remove(cookies);

  const response = await next();
  session.forEach((cookie) => response.headers.append("set-cookie", cookie));
  return response;
});

/**
 * Runs the form a request carries. A form that worked leads back to its page, so a reload does not send it
 * twice; a refused one shows the page with the reason; a guest who needs an account is led to it.
 */
const submit = defineMiddleware(async (context, next) => {
  const { request, cookies, locals, url } = context;
  const { action, setActionResult, serializeActionResult } = getActionContext(context);
  if (action?.calledFrom !== "form") return next();
  const result = await action.handler();
  const needsAccount = result.error?.code === "UNAUTHORIZED" && !locals.visitor.username;
  if (result.error && !needsAccount) {
    locals.notice = isInputError(result.error) ? result.error.issues[0]?.message : result.error.message;
    setActionResult(action.name, serializeActionResult(result));
    return next();
  }
  notice.write(cookies, result.error?.message ?? String(result.data));
  const from = new URL(request.headers.get("referer") ?? url.pathname, url);
  return context.redirect(needsAccount ? "/account" : from.pathname + from.search, 303);
});

export const onRequest = sequence(protect, connect, submit);
