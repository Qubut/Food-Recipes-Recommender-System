import table from "../../../tables/foods.csv?raw";

/** Every food the recommender knows, with the name of its picture, which some lack. */
const pictures = new Map(
  table
    .trim()
    .split("\n")
    .slice(1)
    .map((line) => [line.slice(0, line.indexOf(",")), line.slice(line.lastIndexOf(",") + 1)]),
);

/** The picture of a food, or of the plain bag it came home in when nobody has one. */
export const picture = (name: string) => pictures.get(name) || "paper-bag";

/** The recommender's own name for what a person typed, who may have written it in the plural. */
export const known = (typed: string) =>
  [typed, typed.replace(/es$/, ""), typed.replace(/s$/, ""), typed.replace(/ies$/, "y"), typed.replace(/ves$/, "f")].find((name) => pictures.has(name));

/** Up to three known foods that share a word with what a person typed, the plainest first. */
export function similar(typed: string) {
  const words = typed.split(/[^a-z]+/).flatMap((word) => known(word) ?? []);
  const shares = (name: string) => words.filter((word) => name.split(" ").includes(word)).length;
  const foods = [...pictures.keys()].filter((name) => shares(name) > 0);
  return foods.sort((a, b) => shares(b) - shares(a) || a.length - b.length).slice(0, 3);
}
