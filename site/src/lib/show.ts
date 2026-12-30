import { PUBLIC_PHOTOS } from "astro:env/server";
import type { Stock } from "../client";
import { known, picture } from "./foods";

/** One Worker holds at most 20,000 files on the free plan, so the pictures are spread over three. */
const parts = [0, 1, 2].map((number) => PUBLIC_PHOTOS.replace("{part}", String(number)));
/** Where the pictures may be loaded from. */
export const photoHosts = [...new Set(parts.map((address) => new URL(address).origin))];

/** The cut-out picture of an ingredient. */
export const cutout = (name: string) => `${parts[0]}/ingredients/${picture(name)}.webp`;

/** The ingredients that the name of a dish mentions, such as the carrot of "Glazed Carrots". */
export const pictured = (dish: string) => dish.toLowerCase().split(/[^a-z]+/).flatMap((word) => known(word) ?? []);

/** The photograph of a dish; not every dish has one, so show it through `Photo`. */
export const dishPhoto = (recipe: number) => `${parts[recipe % parts.length]}/${recipe}.webp`;

const whole = new Intl.NumberFormat("en", { maximumFractionDigits: 0 });
export const number = (value: number) => whole.format(value).replaceAll(",", "\u202f");

/** The recommender's names for limits and food classes, as words. */
export const words = (names: string | string[]) => [names].flat().join(", ").replaceAll("_", " ");

/** How warm a dish is: the share of its ingredients that are at home. */
export const warmth = ({ uses, missing }: { uses: string[]; missing: string[] }) =>
  uses.length / Math.max(1, uses.length + missing.length);

/** Whether a food has to be used within two weeks, so one meal usually finishes it. */
export const spoilsSoon = ({ days_left }: Stock) => days_left != null && days_left <= 14;

/** How long a food still keeps, said only when it has to be used soon. */
export function keeps(food: Stock) {
  if (!spoilsSoon(food)) return undefined;
  const days = food.days_left ?? 0;
  if (days < 0) return "past its time, check it";
  return days === 0 ? "last day" : `${days} ${days === 1 ? "day" : "days"} left`;
}

/** The same page with other query values; an undefined one is removed. */
export function link({ pathname, searchParams }: URL, values: Record<string, string | number | undefined>) {
  const query = new URLSearchParams(Object.entries({ ...Object.fromEntries(searchParams), ...values }).flatMap(([key, value]) => (value === undefined ? [] : [[key, String(value)]])));
  return query.size > 0 ? `${pathname}?${query}` : pathname;
}
