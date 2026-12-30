[Home](../README.md) / docs / **diets**

# What halal and kosher mean in this program

The app removes a dish when its ingredient list shows something the chosen diet forbids, and it says "check the label" when the list leaves the question open. This page gives the sentence behind each rule of the two religious diets, so that somebody who knows them better can check and correct the choice. It is a reading of texts by the authors of a program, not religious advice.

The rules themselves are the constants `HALAL` and `KOSHER` in the [filtering crate](../crates/filtering/src/lib.rs).

## Halal

| Rule | Source |
| --- | --- |
| No pork | Quran 2:173: "He has only forbidden to you dead animals, blood, the flesh of swine, and that which has been dedicated to other than Allah." |
| No blood | Quran 5:3: "Prohibited to you are dead animals, blood, the flesh of swine ..." |
| No alcohol | Quran 5:90 on intoxicants: "defilement from the work of Satan, so avoid it". Codex Alimentarius CAC/GL 24-1997, 3.1.3: "Alcoholic drinks." |
| No amphibians or reptiles | Codex 3.1.1(h): "Animals that live both on land and in water such as frogs, crocodiles and other similar animals." |
| No insects, crickets included | IslamQA (Daruliftaa Birmingham) describes insects as forbidden in the Hanafi, Shafii and Hanbali schools and as conditionally allowed in the Maliki school. Sunan Ibn Majah 3314 allows the locust, so locusts are not counted as insects here. |
| Gelatin: check the label | Codex 3.1.4 forbids additives derived from forbidden animals, so the source decides, and an ingredient list does not name it. |
| Wine vinegar, brewed soy sauce, Dijon mustard: check the label | The schools differ on vinegar made from wine (IslamQA 276185 and 191176), and the certifiers differ on naturally brewed soy sauce. Plain vinegar is allowed: "The best of condiments or condiment is vinegar" (Sahih Muslim 2051a). |

Honey is allowed (Quran 16:69). Shellfish is allowed, as in the Shafii, Maliki and Hanbali schools; the Hanafi school is stricter, and the program does not model that.

## Kosher

| Rule | Source |
| --- | --- |
| No pork, no horse, no rabbit | Leviticus 11:3 allows an animal "that has true hoofs, with clefts through the hoofs, and that chews the cud"; 11:6 names the hare and 11:7 the swine. The horse is not named; it follows from the rule. |
| No shellfish | Leviticus 11:10: "anything in the seas or in the streams that has no fins and scales ... they are an abomination for you". |
| No catfish, shark or caviar | The same rule on fins and scales. OU Kosher names catfish, shark and sturgeon as fish without the right scales. |
| Swordfish: check with whom you eat | OU Kosher "traditionally treats swordfish as non-kosher"; the Conservative movement permits it. |
| No reptiles or amphibians | Leviticus 11:29 and OU Kosher name reptiles. Amphibians are inferred from the same passage. |
| No insects | Leviticus 11:41: "All the things that swarm upon the earth are an abomination". Leviticus 11:22 allows locusts, crickets and grasshoppers. |
| No blood | Leviticus 17:14: "You shall not partake of the blood of any flesh". |
| No meat together with dairy | Exodus 23:19: "You shall not boil a kid in its mother's milk." |
| No poultry together with dairy | OU Kosher: "Poultry or venison cooked in milk ... is rabbinically prohibited." |
| Gelatin: check the label | OU Kosher accepts it only from kosher animals or fish. |

Honey is allowed (Bekhorot 7b).

## What no ingredient list shows

How an animal was slaughtered, whether a product is certified, whether cheese was made with animal rennet, and whether kitchen equipment touched something forbidden. The app states the first three next to the diet they concern. The Codex guideline stands in for the halal standards GSO 993 and MS 1500, which are sold and were not read.

## Translations

The Quran is quoted from the Sahih International translation, the Torah from the JPS Tanakh (Gender-Sensitive Edition) on [Sefaria](https://www.sefaria.org), the hadith from [sunnah.com](https://sunnah.com). The Codex guideline is published by the [FAO](https://www.fao.org/fao-who-codexalimentarius/).
