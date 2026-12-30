/**
 * What the pages cannot do as plain HTML: turn a password into its key, submit a form as soon as a choice
 * changes, stay in place when a form leads back to the same page, say in words what a missing picture shows,
 * and tell the site that frames them which page is open.
 */
import { PUBLIC_HOME } from "astro:env/client";

const PLACE = "place";

// The frame's own address bar never changes, so the site around it shows the page in its address instead.
// A browser that keeps no cookies in a frame has to open the pages on their own.
if (parent !== self) {
  document.cookie = "kept=1; Path=/; Secure; SameSite=None; Partitioned";
  const page = { path: location.pathname + location.search, title: document.title, kept: document.cookie.includes("kept=1") };
  parent.postMessage(page, PUBLIC_HOME);
}

/**
 * What the server gets in place of the password. The many rounds make each guess slow for somebody who
 * steals the database; they run here because the server has a few milliseconds per request. The username
 * is part of the input, so equal passwords of two people give different keys. A changed count, salt or
 * hash locks every existing account out.
 */
async function keyOf(username: string, password: string): Promise<string> {
  const text = new TextEncoder();
  const secret = await crypto.subtle.importKey("raw", text.encode(password.normalize("NFKC")), "PBKDF2", false, ["deriveBits"]);
  const salt = text.encode(`food-counselling:${username.toLowerCase()}`);
  const bits = await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt, iterations: 600_000 }, secret, 256);
  return Array.from(new Uint8Array(bits), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

document.addEventListener("change", ({ target }) => {
  if (target instanceof HTMLInputElement && target.form?.dataset.submit === "change") target.form.requestSubmit();
});

document.addEventListener("submit", async (event) => {
  const form = event.target as HTMLFormElement;
  sessionStorage.setItem(PLACE, JSON.stringify({ path: location.pathname, top: scrollY, focus: document.activeElement?.id }));
  // A password field has no name, so the browser never sends it; its key goes into the hidden field beside it.
  const passwords = [...form.querySelectorAll<HTMLInputElement>("input[type=password]")];
  if (passwords.length === 0) return;
  event.preventDefault();
  const username = String(new FormData(form).get("username") ?? form.dataset.username);
  await Promise.all(
    passwords.map(async (password) => {
      const key = password.parentElement?.querySelector<HTMLInputElement>("input[type=hidden]");
      if (key) key.value = await keyOf(username, password.value);
    }),
  );
  form.submit();
});

/** The pictures are hosted apart from the pages. One that does not load gives way to its text, which is empty for decoration. */
const inWords = (picture: HTMLImageElement) =>
  picture.replaceWith(Object.assign(document.createElement("span"), { textContent: picture.alt }));

for (const picture of [...document.images]) if (picture.complete && picture.naturalWidth === 0) inWords(picture);
document.addEventListener("error", ({ target }) => target instanceof HTMLImageElement && inWords(target), true);

const place = JSON.parse(sessionStorage.getItem(PLACE) ?? "null");
sessionStorage.removeItem(PLACE);
if (place?.path === location.pathname) {
  scrollTo({ top: place.top, behavior: "instant" });
  if (place.focus) document.getElementById(place.focus)?.focus({ preventScroll: true });
}
