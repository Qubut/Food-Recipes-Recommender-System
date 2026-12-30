import type { AstroCookies } from "astro";
import { z } from "astro/zod";
import type { Defaults, LimitView, Preferences, Profile, Recommender } from "../client";
import { zChange, zCritique, zGrams, zLeft, zMealTime, zRequest } from "../client/zod.gen";
import { guest } from "./cookies";

/** Who a page is for. A guest has preferences, but no name and nothing logged. */
export type Visitor = Omit<Profile, "username"> & { username?: string };

/**
 * The signed-in account, or the guest whose preferences this browser holds. An account that has no fridge
 * and no limits yet takes over what the guest entered.
 */
export async function visitor(api: Recommender, cookies: AstroCookies): Promise<Visitor> {
  const entered = guest.read(cookies);
  const signedOut: Visitor = { preferences: entered ?? { pantry: {}, limits: [] }, ratings: [], meals: [] };
  if (!cookies.has("__Host-session")) return signedOut;
  const { data, response } = await api.profile({ throwOnError: false });
  if (!data) {
    if (response?.status !== 401) throw new Error("The profile could not be read.");
    return signedOut;
  }
  if (!entered) return data;
  guest.remove(cookies);
  if (Object.keys(data.preferences.pantry).length + data.preferences.limits.length > 0) return data;
  await api.setPreferences({ body: entered });
  return { ...data, preferences: entered };
}

/** Saves changed preferences with the account, or in the guest's browser until it is closed. */
export async function savePreferences({ api, visitor }: App.Locals, cookies: AstroCookies, change: Partial<Preferences>): Promise<void> {
  const preferences = { ...visitor.preferences, ...change };
  if (visitor.username) await api.setPreferences({ body: preferences });
  else guest.write(cookies, preferences);
}

/** What the address of a page asks for. A value the site never offers counts as absent. */
export const zAsked = z
  .object({
    meal: zMealTime.optional().catch(undefined),
    dish: z.coerce.number().optional().catch(undefined),
    q: z.string().trim().min(1).optional().catch(undefined),
    like: z.coerce.number().optional().catch(undefined),
    change: zChange.optional().catch(undefined),
  })
  .transform(({ like, change, ...asked }) => ({ ...asked, critique: zCritique.safeParse({ recipe: like, change }).data }));

type Settings = { defaults: Defaults; limits: LimitView[] };
let settings: Settings | undefined;

/** The recommender's own settings, the same for everybody until the next release. */
export async function serverSettings(api: Recommender): Promise<Settings> {
  settings ??= { defaults: (await api.defaults()).data, limits: (await api.limits()).data };
  return settings;
}

/** The visitor's local date as `YYYY-MM-DD`, and the hour. */
export function clock(timeZone: string) {
  const now = new Date();
  return {
    date: new Intl.DateTimeFormat("en-CA", { timeZone, dateStyle: "short" }).format(now),
    hour: Number(new Intl.DateTimeFormat("en", { timeZone, hour: "numeric", hourCycle: "h23" }).format(now)),
  };
}

/** The visitor's day so far: what they ate, what is left of it and which meal it is about. */
export function today({ visitor: { preferences, meals }, timeZone, asked }: App.Locals, defaults: Defaults) {
  const { date, hour } = clock(timeZone);
  const eaten = meals.filter(({ day }) => day === date);
  const target = preferences.target_kcal ?? defaults.kcal_per_day;
  const left = (key: "kcal" | "protein" | "carbohydrates" | "fat", day: number) =>
    Math.max(0, eaten.reduce((rest, meal) => rest - meal[key], day));
  const now = zMealTime.extract(["breakfast", "lunch", "dinner"]).options.find((name) => {
    const { from, to } = defaults.meal_hours[name];
    return from <= hour && hour < to;
  });
  return {
    eaten,
    target,
    left: {
      kcal: left("kcal", target),
      protein: left("protein", defaults.protein_per_day),
      carbohydrates: left("carbohydrates", defaults.carbohydrates_per_day),
      fat: left("fat", defaults.fat_per_day),
    },
    meal: asked.meal ?? now ?? "snack",
  };
}

/** A nutrient that is used up is left out: the recommender takes no serving of zero grams. */
const zNutrient = zGrams.min(1).optional().catch(undefined);
const zQuestion = zRequest.extend({ left: zLeft.extend({ protein: zNutrient, carbohydrates: zNutrient, fat: zNutrient }) });

/** What the page asks the recommender. Fields the recommender does not take, such as names, are dropped. */
export function question(locals: App.Locals, defaults: Defaults) {
  const { visitor, asked } = locals;
  const { left, target, meal } = today(locals, defaults);
  const { date } = clock(locals.timeZone);
  /** Whole days from a stored date until the visitor's today. A date ahead of it counts as today. */
  const since = (day: string) => Math.max(0, Math.round((Date.parse(date) - Date.parse(day.slice(0, 10))) / 86_400_000));
  return zQuestion.parse({
    ...visitor.preferences,
    weights: visitor.preferences.weights ?? defaults.weights,
    verdicts: visitor.ratings,
    pantry: Object.fromEntries(Object.entries(visitor.preferences.pantry).map(([food, day]) => [food, since(day)])),
    eaten: [
      ...visitor.meals.map(({ recipe, day }) => ({ recipe, days: since(day) })),
      ...visitor.ratings.map(({ recipe, at }) => ({ recipe, days: since(at) })),
    ],
    left,
    day_kcal: target,
    meal,
    critique: asked.critique,
  });
}
