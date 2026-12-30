import { ActionError, defineAction } from "astro:actions";
import { z } from "astro/zod";
import { zDeletion, zLogin, zMeal, zMealInput, zPasswordChange, zPreferences, zSignUp, zVerdict } from "../client/zod.gen";
import { shopping } from "../lib/cookies";
import { known, similar } from "../lib/foods";
import { clock, savePreferences } from "../lib/visitor";

const oneIngredient = z.object({
  ingredient: z.string().trim().toLowerCase().min(1, "Type an ingredient first.").max(60, "That name is too long."),
});

/** The fridge once the foods `gone` are used up or thrown away. */
const without = ({ visitor }: App.Locals, gone: string[]) =>
  Object.fromEntries(Object.entries(visitor.preferences.pantry).filter(([food]) => !gone.includes(food)));

/**
 * Every form of the site. A handler answers with the sentence the page then shows; what the recommender
 * refuses is shown in its own words.
 */
export const server = {
  stock: defineAction({
    accept: "form",
    input: oneIngredient,
    handler: async ({ ingredient: typed }, { locals, cookies }) => {
      const ingredient = known(typed);
      if (!ingredient) {
        const others = similar(typed);
        const hint = others.length > 0 ? `Try ${others.join(", ")}.` : "Try a simpler word.";
        throw new ActionError({ code: "BAD_REQUEST", message: `No recipe uses “${typed}”. ${hint}` });
      }
      const { pantry } = locals.visitor.preferences;
      await savePreferences(locals, cookies, { pantry: { ...pantry, [ingredient]: clock(locals.timeZone).date } });
      return `${ingredient} is in your fridge.`;
    },
  }),
  unstock: defineAction({
    accept: "form",
    input: oneIngredient,
    handler: async ({ ingredient }, { locals, cookies }) => {
      await savePreferences(locals, cookies, { pantry: without(locals, [ingredient]) });
      return `${ingredient} is out of your fridge.`;
    },
  }),
  limit: defineAction({
    accept: "form",
    input: zPreferences.pick({ limits: true, weights: true, portion: true, max_minutes: true }),
    handler: async (chosen, { locals, cookies }) => {
      await savePreferences(locals, cookies, chosen);
      return "Your limits are saved.";
    },
  }),
  resetWishes: defineAction({
    accept: "form",
    handler: async (_, { locals, cookies }) => {
      await savePreferences(locals, cookies, { weights: null, portion: null, max_minutes: null });
      return "Wishes, time and portion are back to the start.";
    },
  }),
  aim: defineAction({
    accept: "form",
    input: zPreferences.pick({ target_kcal: true }),
    handler: async (target, { locals, cookies }) => {
      await savePreferences(locals, cookies, target);
      return "Your daily energy is saved.";
    },
  }),

  shop: defineAction({
    accept: "form",
    input: z.object({ ingredient: z.array(oneIngredient.shape.ingredient) }),
    handler: async ({ ingredient }, { cookies }) => {
      shopping.write(cookies, [...new Set([...(shopping.read(cookies) ?? []), ...ingredient])]);
      return `On your shopping list: ${ingredient.join(", ")}.`;
    },
  }),
  unshop: defineAction({
    accept: "form",
    input: oneIngredient,
    handler: async ({ ingredient }, { cookies }) => {
      shopping.write(cookies, (shopping.read(cookies) ?? []).filter((name) => name !== ingredient));
      return `${ingredient} is off your shopping list.`;
    },
  }),

  rate: defineAction({
    accept: "form",
    input: zVerdict,
    handler: async ({ recipe, stars }, { locals }) => {
      await locals.api.rate({ path: { recipe }, body: { stars } });
      return "Your rating is saved.";
    },
  }),
  unrate: defineAction({
    accept: "form",
    input: zVerdict.pick({ recipe: true }),
    handler: async ({ recipe }, { locals }) => {
      await locals.api.unrate({ path: { recipe } });
      return "Your rating is gone.";
    },
  }),
  eat: defineAction({
    accept: "form",
    input: zMealInput.omit({ day: true }).extend({ used_up: z.array(z.string()) }),
    handler: async ({ used_up, ...meal }, { locals, cookies }) => {
      const { data } = await locals.api.logMeal({ body: { ...meal, day: clock(locals.timeZone).date } });
      if (used_up.length > 0) await savePreferences(locals, cookies, { pantry: without(locals, used_up) });
      return `Logged ${data.name}, ${Math.round(data.kcal)} kcal.`;
    },
  }),
  uneat: defineAction({
    accept: "form",
    input: zMeal.pick({ id: true }),
    handler: async (path, { locals }) => {
      await locals.api.unlogMeal({ path });
      return "That meal is gone.";
    },
  }),

  signUp: defineAction({
    accept: "form",
    input: zSignUp,
    handler: async (body, { locals }) => {
      await locals.api.signup({ body });
      return `Welcome, ${body.username}.`;
    },
  }),
  logIn: defineAction({
    accept: "form",
    input: zLogin,
    handler: async (body, { locals }) => {
      await locals.api.login({ body });
      return `Welcome back, ${body.username}.`;
    },
  }),
  logOut: defineAction({
    accept: "form",
    handler: async (_, { locals }) => {
      await locals.api.logout();
      return "You are logged out.";
    },
  }),
  changePassword: defineAction({
    accept: "form",
    input: zPasswordChange,
    handler: async (body, { locals }) => {
      await locals.api.changePassword({ body });
      return "Your password is changed.";
    },
  }),
  deleteAccount: defineAction({
    accept: "form",
    input: zDeletion,
    handler: async (body, { locals }) => {
      await locals.api.deleteAccount({ body });
      return "Your account and everything in it is deleted.";
    },
  }),
};
