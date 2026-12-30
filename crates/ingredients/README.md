[Home](../../README.md) / [crates](../README.md) / **ingredients**

# ingredients

Reads which food classes the texts of a recipe hold. [Filtering](../filtering/README.md) decides from the result.

## Steps

1. **Fold.** "Jalapeños" and "jalapeno" become the same word: lowercase, no accents, and each word reduced to its stem ([`fold.rs`](src/fold.rs)).
2. **Look up.** Each ingredient line is looked up in the [class tables](../../tables/README.md). In running text the longest known phrase wins, so "peanut butter" is not read as butter.
3. **Combine.** Classes of the ingredient lines count as held. A food that only the directions mention counts as *possibly* held: "stir in the peanuts" is a warning even when the list forgot them.

A phrase never reaches across a punctuation mark. "Cook the rice. Mix well." mentions no rice mix.

## Unknown ingredients

When the tables do not know a line, the whole dish counts as unknown, and every allergy and diet removes it. A gap in the tables hides a dish instead of breaking a diet. It is closed with a row in [`tables/foods.csv`](../../tables/README.md#columns-of-foodscsv).

## Swaps

`Words::swapped` replaces one ingredient in all texts of a recipe, so the changed dish is read again from the start. That is how [relaxation](../assistant/README.md#the-stages) knows that a swap really helps.
