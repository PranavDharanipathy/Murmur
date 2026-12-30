/* Tests the website in one browser, in the same way in all of them. README.md says what runs where.
     node test.mjs --browser firefox [--address https://...] [--out FOLDER] [--only PART] [--show] [--clipboard] [--udid ID]
   The exit code is 0 only if nothing has failed and at least one test has passed. What a browser cannot do or be told is
   listed as "not tested". */
import fs from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";
import { known, launch, proof } from "./browsers.mjs";
import { contrast, pixels } from "./png.mjs";
import { DOCS, serve } from "./serve.mjs";
import { wait } from "./webdriver.mjs";

const { values: given } = parseArgs({ options: {
  browser: { type: "string" },
  address: { type: "string", default: "" },          // another copy of the site, such as the one that is online
  docs: { type: "string", default: DOCS },
  out: { type: "string", default: "" },               // pictures and results.json
  only: { type: "string", multiple: true, default: [] },
  show: { type: "boolean", default: false },          // with a window
  clipboard: { type: "boolean", default: false },     // may change the real clipboard: only on a machine that is thrown away
  udid: { type: "string" },                           // a certain device of the iOS Simulator
  minutes: { type: "string", default: "10" },
} });
if (!given.browser) throw new Error("say which --browser");
if (given.address && !/^https?:$/.test(new URL(given.address).protocol)) throw new Error("the address must be a web address");

const site = given.address ? null : await serve({ docs: given.docs });
const base = site ? site.base : new URL(given.address).href.replace(/\/?$/, "/");
if (given.out) fs.mkdirSync(given.out, { recursive: true });
const browser = await launch(given.browser, { ...given, port: site?.port, log: given.out && path.join(given.out, "driver.log") });

const tests = [], results = [];
let now, t;
const test = (name, run, look = "light") => tests.push({ name, run, look });
const ok = (yes, what) => { now.checks++; if (!yes) now.faults.push(what); };
const is = (got, want, what) => ok(JSON.stringify(got) === JSON.stringify(want), `${what}: ${JSON.stringify(got)}, not ${JSON.stringify(want)}`);
const missing = why => { now.missing.push(why); };
const shot = async name => t.png(given.out && path.join(given.out, `${String(results.length + 1).padStart(2, "0")}-${name}.png`));

const READY = `$("find") && !$("find").hidden && document.readyState === "complete" && document.fonts.status === "loaded"`;
const STILL = `document.getAnimations().every(a => a.playState !== "running")`;
const FINDING = `document.documentElement.classList.contains("finding")`, SHEET = `$("overview").matches(":popover-open")`, FOCUS = "document.activeElement.id";
const open = async (query = "watch") => {
  await t.go(base + (query && "?" + query));
  await t.until(READY);
  if (site && query && !await t.js("!!window.__errors")) throw new Error("the local server did not put its lines into the page, see watch() in serve.mjs");
};
const quiet = async () => site ? is(await t.js("window.__errors"), [], "errors") : missing("script errors: only the local server can listen for them");
// Only an answer like "unknown command" means that a browser cannot do it. Every other error is a fault.
const cannot = (e, what) => { if (!/^(unknown command|unknown method|unsupported operation)$/.test(e.code)) throw e; missing(`${what}: ${e.message}`); };
const still = () => t.until(STILL);
const drawn = async () => { await t.run("window.__drawn = false; requestAnimationFrame(() => requestAnimationFrame(() => { window.__drawn = true; }))"); await t.until("__drawn"); };
const bring = (css, block = "start") => t.run(`one(${JSON.stringify(css)}).scrollIntoView({ block: "${block}", behavior: "instant" })`);
const search = async () => { await t.click("#open"); await t.until(`${FINDING} && ${FOCUS} === "ask"`); await still(); };
// Types a text into the empty search, and gives what is found: [title, address]
const query = async text => {
  await t.run(`const a = $("ask"); a.value = ""; a.dispatchEvent(new Event("input", { bubbles: true }))`);
  await t.until(`$("hits").hidden && $("notice").hidden`);
  await t.type("#ask", text);
  await drawn();
  await t.until(`$("ask").value === ${JSON.stringify(text)} && (!$("hits").hidden || !$("notice").hidden && !/^Loading/.test($("notice").textContent))`);
  return t.js(`$("hits").hidden ? [] : all("#hits a").map(a => [a.querySelector("b").textContent, a.getAttribute("href")])`);
};

test("the page loads without errors", async () => {
  const from = site?.log.length;
  await open("");
  is(await t.js("document.title"), "Murmur: free speech to text on your own computer", "title");
  ok(await t.js(`[...document.fonts].some(f => /Instrument Sans/.test(f.family) && f.status === "loaded")`), "the font of the page is not in use");
  is(await t.js(`performance.getEntriesByType("resource").map(e => new URL(e.name).host).filter(h => h !== location.host)`), [], "requests to other hosts");
  is(await t.js("document.cookie"), "", "cookies");
  is(await t.js("localStorage.length"), 0, "things kept by a visit alone");
  if (site) {
    const got = site.log.slice(from);
    is(got.filter(x => x.status >= 400).map(x => x.path), [], "requests that failed");
    ok(!got.some(x => /find\.json|\.mp3/.test(x.path)), "the search list or the recording is loaded before anybody asks for it");
  } else missing("failed requests: only the local server writes them down");
  await shot("top");
  for (const id of ["example", "does", "limits", "install", "speed", "text", "privacy", "help", "contribute", "credits"]) { await bring("#" + id); await drawn(); await wait(250); await shot(id); }
  await open();
  await t.run(`scrollTo(0, document.documentElement.scrollHeight)`);
  await search();
  await query("names");
  await quiet();
});

test("the search finds what is there", async () => {
  await open();
  await search();
  await shot("search-open");
  const first = [
    ["mac", /will-not-run$/], ["amd", /will-not-run$/], ["intel", /will-not-run$/], ["vram", /should-run$|which-card$/], ["5070", /tested$|should-run$/],
    ["names", /#names$/], ["transcibe", /#transcribe$|commands\.md/], ["micrphone", /#|\.md/], ["exit code 5", /exit-code/], ["uninstall", /uninstall|#help$/],
  ];
  for (const [text, place] of first) {
    const found = await query(text);
    ok(found.length && place.test(found[0][1]), `"${text}" finds ${JSON.stringify(found.slice(0, 2))}`);
    if (text === "mac") await shot("search-mac");
  }
  await query("transcibe");
  is(await t.js(`[one("#hits .group").textContent, one("#hits mark").textContent]`), ["Closest matches", "Transcribe"], "a slip");
  ok(/microphone/i.test((await query("micrphone")).flat().join()), "a slip does not find the microphone");
  await query("names");
  await t.until(`/^\\d+ results?$/.test($("told").textContent)`);
  for (const text of ["subtitles", "rtx 6090", "日本"]) {
    is(await query(text), [], text);
    is(await t.js(`$("notice").firstChild.textContent`), `Nothing found for “${text}”.`, "the answer to " + text);
    await t.until(`$("told").textContent.startsWith("Nothing found")`);
  }
  await shot("search-nothing");
});

test("a result of the search leads to its place", async () => {
  await open();
  await search();
  await query("gpu");
  const hash = await t.js(`one("#hits a").getAttribute("href")`);
  if (t.phone) await t.click("#hits a"); else await t.key("Enter");
  await t.until(`location.hash === ${JSON.stringify(hash)} && !${FINDING}`);
  is(await t.js(`[!!document.activeElement.closest(location.hash), document.activeElement.classList.contains("found")]`), [true, true], "focus and marker at the place");
  await still();
  const top = await t.js("document.activeElement.getBoundingClientRect().top"), bar = await t.js(`one(".top").getBoundingClientRect().bottom`);
  ok(top >= bar - 1 && top < await t.js("innerHeight") - 40, `the place is hidden: ${top}, below the header at ${bar}`);
  await shot("search-place");
  await search();
  await t.click("#open");
  await t.until(`!${FINDING}`);
  is(await t.js(`[${FOCUS}, $("open").getAttribute("aria-label")]`), ["open", "Search"], "closed by the cross");
});

test("the search works with the keyboard", async () => {
  if (t.phone) return missing("the keyboard: a phone has none");
  await open();
  await t.key("/");
  await t.until(`${FINDING} && ${FOCUS} === "ask"`);
  is(await t.js(`$("ask").value`), "", "the / itself is not typed");
  await query("a/b");
  const count = (await query("names")).length, chosen = `[$("ask").getAttribute("aria-activedescendant"), one("[aria-selected=true]").id, $("ask").getAttribute("aria-expanded")]`;
  is(await t.js(chosen), ["hit-0", "hit-0", "true"], "the first is chosen");
  await t.key("ArrowDown");
  is(await t.js(chosen), ["hit-1", "hit-1", "true"], "arrow down");
  await t.key("ArrowUp");
  await t.key("ArrowUp");
  is(await t.js(chosen), ["hit-" + (count - 1), "hit-" + (count - 1), "true"], "arrow up, from start to end");
  await t.key("Escape");
  is(await t.js(`[$("ask").value, ${FINDING}]`), ["", true], "Escape clears");
  await t.key("Escape");
  await t.until(`!${FINDING}`);
  is(await t.js(FOCUS), "open", "Escape closes, and the focus goes back");
  await t.key("Control", "k");
  await t.until(`${FINDING} && ${FOCUS} === "ask"`);
  await t.key("Escape");
  await search();
  const [x, y] = await t.js(`[innerWidth * .1, innerHeight * .9]`);
  await t.press(x, y);
  await t.until(`!${FINDING}`);
  await search();
  await t.click("#slash");
  is(await t.js(`[$("slash").textContent, localStorage.getItem("murmur-slash")]`), ["Turn on the / key", "off"], "the / key is turned off");
  await open();
  await t.key("/");
  is(await t.js(FINDING), false, "the / key is still off after a reload");
  await search();
  await t.click("#slash");
  is(await t.js("localStorage.length"), 0, "nothing is kept when it is on");
});

test("the whole screen of the phone, with its keyboard and bars", async () => {
  if (!browser.kind.screen) return missing("the whole screen: this browser has none, or nothing here can take its picture");
  const screen = name => given.out && browser.screen(path.join(given.out, `${String(results.length + 1).padStart(2, "0")}-screen-${name}.png`));
  await open();
  await wait(1000);
  is(await t.js("document.visibilityState"), "visible", "the page is in front");
  screen("top");
  await t.click(".name"); await t.until(SHEET); await still(); screen("logo");
  if (!t.scripted?.includes(".name")) is(await t.js(`getComputedStyle(one(".name")).outlineStyle`), "none", "a ring after a tap"); await t.click(".name"); await t.until(`!${SHEET}`);
  for (const place of ["", "#speed"]) {
    if (place) await bring(place);
    await search();
    const found = await query("murmur");
    if (!found.length) {               // what the page says, whether the list was asked for, and how a request of our own fares
      const asked = site?.log.filter(x => x.path.endsWith("/find.json")).slice(-3).map(x => [x.status, x.url.split("?")[1], Date.now() - x.at + " ms ago"]);
      await t.run(`window.__own = "no answer"; const from = performance.now(); fetch(one("#find").dataset.index + "&own").then(r => r.text()).then(x => { window.__own = x.length + " letters after " + Math.round(performance.now() - from) + " ms"; }, e => { window.__own = String(e); })`);
      await wait(4000);
      ok(false, `"murmur" finds nothing: ${JSON.stringify([await t.js(`$("notice").textContent`), asked, await t.js("__own"), await t.js(`performance.getEntriesByType("resource").filter(e => /find.json/.test(e.name)).map(e => [e.name.split("?")[1], Math.round(e.startTime), Math.round(e.duration)])`)])}`);
    }
    await wait(1500);
    screen("search" + place.slice(1));
    const [seen, all, top, low, head] = await t.js(`(b => [visualViewport.height, innerHeight, visualViewport.offsetTop, b.bottom, $("field").getBoundingClientRect().top])(one("#sheet .inside").getBoundingClientRect())`);
    ok(head >= top - 1, `the field of the search is outside the visible part: ${head}, which starts at ${top}`);
    if (seen > all - 100) missing("the keyboard on the glass: it did not come");
    else ok(low <= top + seen + 1, `the keyboard covers results: they end at ${low}, the visible part at ${top + seen}`);
    await t.run(`one("#sheet .inside").scrollTop = 1e6`);
    await wait(300);
    screen("search-end" + place.slice(1));
    await t.click("#open");
    await t.until(`!${FINDING}`);
  }
  await bring("#install"); await wait(500); screen("install");
});

test("the search says when its list does not come", async () => {
  if (!site) return missing("a missing list: only the local server can hold it back");
  const place = "/Murmur/site/find.json";
  site.change[place] = send => send(429, "busy", { "cache-control": "no-store" });
  try {
    await open();
    await t.run(`one("#find").dataset.index += "&again"`);   // an address that the browser has not kept from another test
    await search();
    await t.type("#ask", "names");
    await t.until(`!$("notice").hidden && $("notice").textContent.startsWith("The search list could not be loaded.")`);
    await shot("search-failed");
  } finally { delete site.change[place]; }
  await t.click("#notice button");
  await t.until(`!$("hits").hidden`);
  is(await t.js(`one("#hits a").getAttribute("href")`), "#names", "after another try");
});

test("the logo opens into the features", async () => {
  await open();
  await t.click(".name");
  await t.until(`${SHEET} && !$("overview").classList.contains("flying")`);
  await still();
  await shot("logo-sheet");
  const [left, top, right, bottom, w, h, bar] = await t.js(`(r => [r.left, r.top, r.right, r.bottom, innerWidth, innerHeight, one(".top").getBoundingClientRect().bottom])($("overview").getBoundingClientRect())`);
  ok(left >= 0 && right <= w && top >= bar - 1 && bottom <= h + 1, `the sheet does not fit: ${[left, top, right, bottom]} in ${w} x ${h}`);
  is(await t.js(`all("#overview .four a").map(a => { const r = a.getBoundingClientRect(), at = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return a.contains(at); })`), [true, true, true, true], "the four features can be reached");
  is(await t.js(`getComputedStyle(one("#overview .words")).opacity`), "1", "the words are there");
  await t.click(".name");
  await t.until(`!${SHEET}`);
  if (!t.phone) {
    await t.click(".name");
    await t.until(SHEET);
    await t.key("Escape");
    await t.until(`!${SHEET}`);
    is(await t.js(`document.activeElement.className.split(" ")[0]`), "name", "Escape gives the focus back");
  }
  for (const hash of await t.js(`all("#overview a").map(a => a.getAttribute("href")).filter(h => h[0] === "#")`)) {
    await t.click(".name");
    await t.until(SHEET);
    await still();
    await t.click(`#overview a[href="${hash}"]`);
    await t.until(`!${SHEET} && location.hash === "${hash}"`);
    const [inside, top, bar] = await t.js(`[!!document.activeElement.closest("${hash}"), document.activeElement.getBoundingClientRect().top, one(".top").getBoundingClientRect().bottom]`);
    ok(inside && top >= bar - 1 && top < h, `${hash}: focus inside ${inside}, at ${top}, header to ${bar}`);
  }
  await search();
  is(await t.js(SHEET), false, "the search and the logo sheet are open together");
  await quiet();
});

test("the page stays in its place while a sheet opens and closes", async () => {
  await open();
  await bring("#speed");
  await drawn();
  const at = await t.js("scrollY");
  // At a point of the window: a click on an element would let the driver scroll
  const hit = async css => t.phone ? t.click(css) : t.press(...await t.js(`(r => [r.x + r.width / 2, r.y + r.height / 2])(one("${css}").getBoundingClientRect())`));
  for (const [css, state] of [[".name", SHEET], ["#open", FINDING]]) {
    for (const now of [state, `!${state}`]) {
      await hit(css);
      await t.until(now);
      await still();
      const y = await t.js("scrollY");
      ok(Math.abs(y - at) <= 1, `${css}, ${now === state ? "open" : "closed"}: the page has moved from ${at} to ${y}`);
    }
  }
});

// The three colours of docs/website.md
const LIME = "rgb(163, 230, 53)", WHITE = "rgb(247, 249, 245)", CHARCOAL = "rgb(37, 43, 39)";
const COPY = "#install-program .copy", COMMAND = "irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex";
const REFUSED = "The browser did not allow copying. " + (browser.kind.phone ? "Hold a finger on the command, then choose Copy." : `The command is selected, press ${process.platform === "darwin" ? "Cmd" : "Ctrl"}+C.`);
test("copying: the tick, the ring, and what happens if it is refused", async () => {
  await open();
  if (!site) return missing("copying: without the local server it would change the real clipboard");
  const face = `(b => [b.classList.contains("on"), b.querySelector(".word > span").firstChild.data])(one("${COPY}"))`;
  const ring = `parseFloat(getComputedStyle(one("#install-program circle")).strokeDasharray)`, box = `(r => [r.width, r.height])(one("${COPY}").getBoundingClientRect())`;
  await bring("#install-program");
  const [before, size] = [await t.js(ring), await t.js(box)];
  await t.click(COPY);
  await t.until(`$("told").textContent === "Copied"`);
  await still();
  is(await t.js(face), [true, "Copied"], "the button after copying");
  is(await t.js(`all("${COPY} .swap > *").map(e => getComputedStyle(e).opacity)`), ["0", "1"], "the icon has become a tick");
  is(await t.js("__clip"), [COMMAND], "what was copied");
  const after = await t.js(ring);
  ok(after > before + .2 && after < 1, `the ring does not grow: from ${before} to ${after}`);
  is(await t.js(box), size, "the button has changed its size");
  is(await t.js(`[$("did-1").checked, localStorage.length]`), [false, 0], "copying alone must not tick the step");
  await shot("copied");
  await t.until(`!one("${COPY}").classList.contains("on")`, 8000);
  is((await t.js(face))[1], "Copy", "the button some seconds later");
  is(await t.js(`all(".cmd").map(c => c.querySelectorAll(".copy").length)`), [1, 1, 1, 1], "a button at every command");
  await t.run(`window.__copy = "refuse"`);   // with "window.": Firefox gives every script its own variables
  await t.click("#download-model .copy");
  await t.until(`!one("#download-model .trouble").hidden`);
  is(await t.js(`[one("#download-model .copy").classList.contains("on"), String(getSelection()).trim(), $("told").textContent, one("#download-model .trouble").textContent]`), [false, "murmur setup", REFUSED, REFUSED], "a refused copy");
  await shot("copy-refused");
});

test("the real clipboard gets the command", async () => {
  if (!given.clipboard) return missing("the real clipboard: not without --clipboard");
  await open("");
  await bring("#install-program");
  await t.click(COPY);
  await t.until(`$("told").textContent === "Copied" || !one("#install-program .trouble").hidden`);
  if (t.scripted?.includes(COPY)) return missing("the clipboard: a browser gives it only to a real finger");
  is(await t.js(`$("told").textContent`), "Copied", "the browser's answer");
  if (browser.clipboard) return is(browser.clipboard().trim(), COMMAND, "the clipboard");
  if (!browser.kind.paste) return missing("what is in the clipboard: nothing here can read it, only the browser's answer was checked");
  await search();
  await t.key(process.platform === "darwin" ? "Meta" : "Control", "v");
  await t.until(`$("ask").value !== ""`);
  is(await t.js(`$("ask").value`), COMMAND, "pasted");
});

const FILLED = `all(".fill").map(e => /^(none|matrix\\(1, 0, 0, 1, 0, 0\\))$/.test(getComputedStyle(e).transform))`, COUNT = `$("count").firstChild.data`;
test("the three steps: ticked, kept, cleared", async () => {
  await open();
  const did = `[1, 2, 3].map(n => $("did-" + n).checked)`;
  for (const n of [1, 2, 3]) {
    await bring(`#did-${n}`, "center");
    await t.click(`#did-${n}`);
    await t.until(`$("did-${n}").checked && !$("count").classList.contains("moving")`);
    await still();
    is(await t.js(COUNT), ["1 of 3 steps ticked", "2 of 3 steps ticked", "All three steps ticked. Next: "][n - 1], "the line after step " + n);
    is(await t.js(FILLED), [true, n > 1, n > 2, n > 2], "the bars after step " + n);
    is(await t.js(`(e => [getComputedStyle(e, "::before").borderTopLeftRadius, getComputedStyle(e.querySelector("path")).opacity])(one("label:has(#did-${n}) .box"))`), ["0px", "1"], "a square box with a tick, step " + n);
    if (n === 1) await shot("one-step");
  }
  await shot("three-steps");
  is(await t.js(`localStorage.getItem("murmur-steps")`), "111", "what is kept");
  await open();
  is([await t.js(did), await t.js(FILLED), await t.js(`$("told").textContent`)], [[true, true, true], [true, true, true, true], ""], "after a reload");
  await bring("#clear", "center");
  await t.click("#clear");
  await still();
  is([await t.js(did), await t.js(FILLED), await t.js("localStorage.length"), await t.js(FOCUS), await t.js(COUNT)], [[false, false, false], [false, false, false, false], 0, "count", "Tick a step when you have done it"], "cleared");
  is(await t.js(`getComputedStyle($("kept")).visibility`), "hidden", "the button to clear");
  if (!t.phone) {
    await t.run(`$("did-2").focus()`);
    await t.key(" ");
    is(await t.js(did), [false, true, false], "the space key ticks");
  }
  await quiet();
});

test("a tick that cannot be kept says so", async () => {
  if (!site) return missing("a full storage: only the local server can play it");
  await open("watch&full");
  await bring("#did-1", "center");
  await t.click("#did-1");
  await t.until(`!one("#install-program .trouble").hidden`);
  is(await t.js(`[$("did-1").checked, one("#install-program .trouble").textContent]`), [true, "This browser cannot keep your ticks. They stay until you close the page."], "a full storage");
});

test("the wrong word changes into the right one", async () => {
  await open();
  await bring("#word", "center");
  await t.until(`all("#giant > .under").length === 3`);
  const state = `[$("giant").firstChild.data, all("#giant > .under").length, all("#giant .letters").length, $("who").textContent, $("turn").textContent]`;
  is(await t.js(state), ["Dargomolev", 3, 0, "Murmur wrote", "Show what was read"], "at first");
  await shot("word-wrong");
  await t.click("#turn");
  await t.until(`!$("giant").classList.contains("moving")`);
  is(await t.js(state), ["dorogomilov", 0, 0, "Read aloud", "Show what Murmur wrote"], "after one click");
  is(await t.js(`$("told").textContent`), "Read aloud: dorogomilov", "what is said");
  await shot("word-right");
  await t.click("#turn");
  await t.until(`!$("giant").classList.contains("moving")`);
  is(await t.js(state), ["Dargomolev", 3, 0, "Murmur wrote", "Show what was read"], "after two clicks");
  // A line stands under its letter: compared with the place of the letter in this browser
  const far = await t.js(`(() => {
    const g = $("giant"), n = document.createRange(), lines = all("#giant > .under").map(u => u.getBoundingClientRect());
    return [1, 6, 8].map((i, k) => { n.setStart(g.firstChild, i); n.setEnd(g.firstChild, i + 1); const r = n.getBoundingClientRect();
      return Math.max(Math.abs((r.left + r.right) / 2 - (lines[k].left + lines[k].right) / 2) / r.width, lines[k].top < r.top + r.height / 2 ? 9 : 0); });
  })()`);
  ok(far.every(x => x < .2), "the lines do not stand under the wrong letters: " + far);
  ok(await t.js(`$("giant").getBoundingClientRect().right <= innerWidth`), "the word does not fit");
  await quiet();
});

test("the recording plays", async () => {
  await open();
  await t.run(`$("sound").muted = true`);
  await bring("#player", "center");
  const face = `[$("play").classList.contains("on"), one("#play .word").textContent, $("sound").paused]`;
  await t.click("#play");
  await t.until(`$("sound").currentTime > .7 || !$("mute").hidden`, 20_000);
  is(await t.js(`$("mute").textContent`), "", "the page says that it cannot play");
  is(await t.js(face), [true, "Pause", false], "while it plays");
  const long = await t.js(`$("sound").duration`);
  ok(long > 10.8 && long < 11.3, "the length of the recording: " + long);
  ok(await t.js(`parseFloat(one(".phrase").style.getPropertyValue("--sound")) < 100`), "the colour does not follow the sound");
  ok(await t.js(`Math.abs(parseFloat($("clock").textContent) - $("sound").currentTime) < .4`), "the clock does not follow the sound");
  await shot("recording");
  const [bar, line, paper] = await t.js(`(c => [c.appearance || c.webkitAppearance, c.getPropertyValue("--soft").trim(), getComputedStyle(document.body).backgroundColor])(getComputedStyle($("seek")))`), hex = [1, 3, 5].map(i => parseInt(line.slice(i, i + 2), 16));
  ok(bar === "none" && contrast(hex, paper.match(/\d+/g).map(Number)) >= 3, `the bar of the recording is hard to see: ${bar}, ${line} on ${paper}`);
  await t.click("#play");
  await t.until(`$("sound").paused && !$("sound").ended`, 4000);   // long before it ends by itself
  is(await t.js(face), [false, "Play the recording", true], "after pause");
  await t.run(`const s = $("seek"); s.value = 9.5; s.dispatchEvent(new Event("input", { bubbles: true }))`);
  await t.until(`Math.abs($("sound").currentTime - 9.5) < .2`);
  await t.click("#play");
  await t.until(`$("sound").ended`, 15_000);
  await t.until(`$("clock").textContent === "11.0 s"`);
  await t.until(`!$("play").classList.contains("on")`);
  is(await t.js(`${face}.slice(0, 2)`), [false, "Play the recording"], "at the end");
  await t.click("#play");
  await t.until(`!$("sound").paused && !$("sound").ended && $("sound").currentTime > .2 && $("sound").currentTime < 5`);
  is(await t.js(face), [true, "Pause", false], "played once more");
  await t.click("#play");
  await quiet();
  if (!site) return missing("a missing recording: only the local server can hold it back");
  const place = "/Murmur/site/kennedy-1961.mp3";
  site.change[place] = send => send(404, "", { "cache-control": "no-store" });
  try {
    await open();
    await t.run(`$("sound").muted = true; $("sound").src = "site/kennedy-1961.mp3?missing"`);
    await bring("#player", "center");
    await t.click("#play");
    await t.until(`!$("mute").hidden`);
    is(await t.js(`[$("mute").textContent, $("play").classList.contains("on")]`), ["The recording cannot be played.", false], "a missing recording");
  } finally { delete site.change[place]; }
});

// The two sheets, one after the other, over a dark and a light place of the page
async function sheets(run) {
  for (const place of ["#main", "#speed"]) for (const [css, act, shut] of [["#overview", ".name", ".name"], ["#sheet", "#open", "#open"]]) {
    await bring(place);
    await t.click(act);
    await t.until(css === "#sheet" ? FINDING : SHEET);
    await still();
    await run(css, place);
    await t.click(shut);
    await t.until(css === "#sheet" ? `!${FINDING}` : `!${SHEET}`);
    await still();
  }
}
const BLUR = css => `["::before", "i::before"].map(p => { const e = one("${css} .glass" + (p[0] === "i" ? " i" : "")), c = getComputedStyle(e, "::before"); return c.display === "none" || getComputedStyle(one("${css} .glass")).display === "none" ? "none" : c.backdropFilter || c.webkitBackdropFilter || "none"; })`;
// The words are hidden for a picture of what lies behind them; the worst dot in it counts
async function readable(css, where) {
  if (browser.kind.flat && !/^none/.test((await t.js(BLUR(css)))[0])) return missing("whether words on glass can be read: the pictures of a Firefox without a window leave the blur out");
  await t.run(`one("${css} .inside").style.visibility = "hidden"; getSelection().removeAllRanges()`);
  await drawn();
  await wait(200);
  // Safari on a phone adds what lies below its bars. A dot in the corner of the page shows where the page begins.
  if (t.phone) await t.run(`const d = document.createElement("i"); d.id = "dot"; d.style.cssText = "position:fixed;left:0;top:0;width:6px;height:6px;z-index:99;background:#f0f"; document.body.append(d);`);
  await drawn();
  await wait(100);
  const picture = pixels(await t.png());
  let above = 0;
  if (t.phone) { const dot = ([r, g, b]) => r > 200 && g < 90 && b > 200; while (above < picture.height && !dot(picture.at(2, above))) above++; await t.run(`$("dot").remove()`); if (above === picture.height) return ok(false, "the page is not where it should be in the picture"); }
  const [x, y, w, h, wide, inks] = await t.js(`(r => [r.x, r.y, r.width, Math.min(r.bottom, innerHeight) - r.y, innerWidth, ["--g-ink", "--g-soft"].map(v => getComputedStyle(one("${css}")).getPropertyValue(v).trim())])(one("${css}").getBoundingClientRect())`);
  await t.run(`one("${css} .inside").style.visibility = ""`);
  const scale = picture.width / wide;
  let worst = 99;
  for (const ink of inks) {
    const colour = [1, 3, 5].map(i => parseInt(ink.slice(i, i + 2), 16));
    for (let a = Math.ceil((x + 9) * scale); a < (x + w - 9) * scale; a += 3) for (let b = above + Math.ceil((y + 9) * scale); b < above + (y + h - 9) * scale && b < picture.height; b += 3) worst = Math.min(worst, contrast(colour, picture.at(a, b)));
  }
  ok(worst >= 4.5, `words on ${css} over ${where} have a contrast of only ${worst.toFixed(2)}`);
}
const glass = async () => {
  await open();
  is(await t.js(`CSS.supports("backdrop-filter", "blur(1px)") || CSS.supports("-webkit-backdrop-filter", "blur(1px)")`), true, "the browser knows glass");
  await sheets(async (css, place) => {
    const blur = await t.js(BLUR(css));
    ok(/blur\(2px\)/.test(blur[0]) && /blur\(16px\)/.test(blur[1]), `${css} is not glass: ${blur}`);
    await shot(`glass-${css.slice(1)}-${place.slice(1)}`);
    await readable(css, place);
  });
};
test("glass: blurred and readable", glass);
test("glass halfway, for the eye", async () => {
  await open();
  await t.click(".name");
  await t.until(SHEET);
  await still();
  await t.run(`$("overview").hidePopover(); document.getAnimations().forEach(a => { a.pause(); a.currentTime = 100; })`);
  is(await t.js(`["opacity", "filter", "clipPath"].map(k => [one("#overview"), one("#overview .glass"), one(".top")].map(e => getComputedStyle(e)[k]).join())`), ["1,1,1", "none,none,none", "none,none,none"], "what would switch the blur off");
  await shot("logo-sheet-closing");
  missing("faint stripes while the sheet closes: a person has to look at the picture, and at a real graphics card");
});
// What a browser without glass does: the rule that asks for it is taken out
const solid = async () => {
  await sheets(async (css, place) => {
    is(await t.js(BLUR(css)), ["none", "none"], css + " still has glass");
    const [colour, edge] = await t.js(`(c => [c.backgroundColor, c.boxShadow !== "none" || parseFloat(c.borderTopWidth) > 0])(getComputedStyle(one("${css}")))`);
    ok(/^rgb\(/.test(colour) && edge, `${css} is not solid: ${colour}, edge ${edge}`);
    await shot(`solid-${css.slice(1)}-${place.slice(1)}`);
    if (now.look !== "forced") await readable(css, place);
  });
};
test("the fallback of the glass is solid", async () => {
  await open();
  const cut = await t.run(`let n = 0; for (const s of document.styleSheets) for (let i = s.cssRules.length; i--;) if (/backdrop-filter/.test(s.cssRules[i].conditionText || "")) { s.deleteRule(i); n++; } return n;`);
  is(cut, 1, "rules that ask for glass");
  await solid();
});
for (const look of ["solid", "contrast", "forced"]) test(`no glass if a person asks for less: ${look}`, async () => { await open(); await solid(); }, look);

// The site in a frame has every width, whatever window the browser allows. A frame without scripts shows the page without them.
async function frame(width, height, scripts = true) {
  await t.go(base + "not-there/");
  await t.run(`document.body.className = ""; document.body.innerHTML = '<iframe id="frame" style="border:0;display:block;width:${width}px;height:${height}px" ${scripts ? "" : 'sandbox="allow-same-origin"'} src="${base}"></iframe>'`);
  await t.until(`(d => d && d.URL !== "about:blank" && d.readyState === "complete" && d.fonts.status === "loaded" ${scripts ? '&& !d.querySelector("#find").hidden' : ""})($("frame").contentDocument)`, 20_000);
}
const IN = body => `const w = $("frame").contentWindow, d = w.document, q = s => d.querySelector(s); ${body}`;
// Text or controls that stick out at the side, and text that its button cuts off
const OUT = `
  const wide = d.documentElement.clientWidth, bad = [], put = (e, why) => bad.push(why + ": " + (e.id || e.textContent.trim().slice(0, 25)));
  if (d.scrollingElement.scrollWidth > wide) bad.push("scrolls sideways by " + (d.scrollingElement.scrollWidth - wide));
  const walk = d.createTreeWalker(d.body, 4), n = d.createRange();
  while (walk.nextNode()) {
    const e = walk.currentNode.parentElement;
    if (!walk.currentNode.data.trim() || !e.getClientRects().length || e.closest("script, .unseen, .doctor, .net thead, .inside") || w.getComputedStyle(e).visibility === "hidden") continue;
    n.selectNodeContents(walk.currentNode);
    for (const r of n.getClientRects()) if (r.width && (r.right > wide + 1 || r.left < -1)) { put(e, "text outside"); break; }
  }
  for (const e of d.querySelectorAll("button, .go, .tick, #seek")) { const r = e.getBoundingClientRect(); if (r.width && (r.right > wide + 1 || r.left < -1)) put(e, "control outside"); }
  for (const e of d.querySelectorAll("button, .cmd code")) if (e.clientWidth && e.scrollWidth > e.clientWidth + 1) put(e, "cut off by " + (e.scrollWidth - e.clientWidth));`;
test("no sideways scrolling at any width", async () => {
  await frame(320, 900);
  await t.run(IN(`d.querySelectorAll("main > section").forEach(s => { s.style.contentVisibility = "visible"; }); d.querySelectorAll("details").forEach(x => { x.open = true; });`));
  for (const [width, height] of [[320, 640], [344, 882], [360, 740], [375, 667], [390, 844], [414, 896], [430, 932], [480, 800], [540, 720], [600, 960], [667, 375], [740, 360], [760, 900], [768, 1024], [820, 1180], [912, 1368], [928, 900], [1024, 768], [1100, 800], [1280, 720], [1366, 680], [1440, 900], [1600, 900], [1920, 1080], [2560, 1300]]) {
    is(await t.run(IN(`$("frame").style.width = "${width}px"; $("frame").style.height = "${height}px"; ${OUT} return bad;`)), [], `at ${width} x ${height}`);
    const head = await t.run(IN(`const r = s => { const b = q(s).getBoundingClientRect(); return [b.left, b.right]; }; return [r(".name"), r("#links"), r("#open")].filter(x => x[1] > x[0]);`));
    ok(head.every((x, i) => !i || x[0] >= head[i - 1][1] - 1), `the header overlaps at ${width}: ${JSON.stringify(head)}`);
    for (const [css, act, shut] of [["#overview", `q("#overview").showPopover()`, `q("#overview").hidePopover()`], ["#sheet", `q("#open").click()`, `q("#open").click()`]]) {
      await t.run(IN(act));
      await t.until(`$("frame").contentDocument.querySelector("${css}").getBoundingClientRect().width > 0`, 2000);   // Safari on a phone may need a moment
      const [left, right] = await t.run(IN(`const r = q("${css}").getBoundingClientRect(); const x = [r.left, r.right]; ${shut}; return x;`));
      ok(left >= 0 && right <= width && right - left > 250, `${css} at ${width}: from ${left} to ${right}`);
    }
  }
  is(await t.run(IN(`$("frame").style.width = "740px"; $("frame").style.height = "360px"; return w.getComputedStyle(q(".top")).position;`)), "relative", "the header leaves a low window");
});
test("the browser's own window", async () => {
  await open("");
  const own = body => `const w = window, d = document, q = s => d.querySelector(s); ${body}`;
  for (const [width, height] of t.phone ? [[0, 0]] : [[1440, 900], [1024, 768], [600, 800]]) {
    if (width) await t.size(width, height);
    is(await t.run(own(OUT + " return bad;")), [], "at " + await t.js("innerWidth + ' x ' + innerHeight"));
    await shot("window-" + (width || "phone"));
  }
  if (!t.phone) await t.size(1280, 800);
});
const SMALL = `return [...d.querySelectorAll("button, .tick, #seek, #overview a, #hints a, .go")].filter(e => e.getClientRects().length && !e.matches("#clear") && w.getComputedStyle(e).visibility !== "hidden" && Math.max(e.offsetHeight || 0, e.getBoundingClientRect().height) < (e.closest("#overview") && w.innerWidth > 760 ? 39.9 : 43.9)).map(e => (e.id || e.className || e.textContent.trim().slice(0, 20)) + " " + e.getBoundingClientRect().height);`;
test("everything can be hit with a finger", async () => {
  if (t.phone) {
    await open();
    await t.click(".name");
    await t.until(SHEET);
    await still();
    is(await t.run("const w = window, d = document; " + SMALL), [], "small controls");
    await search();
    is(await t.run("const w = window, d = document; " + SMALL), [], "small controls beside the search");
  }
  for (const width of [390, 820]) {
    await frame(width, 844);
    for (const act of [`q("#overview").showPopover()`, `q("#open").click()`]) {
      await t.run(IN(act));
      is(await t.run(IN(SMALL)), [], "small controls at " + width);
    }
  }
});

test("without scripts the page is complete", async () => {
  await frame(1280, 900, false);
  const shown = `const shown = s => { const e = q(s); return !!e && e.getClientRects().length > 0; };`;
  is(await t.run(IN(`${shown} return ["#find", ".copy", "#play", "#word", ".count", "#kept"].filter(shown);`)), [], "things that cannot work");
  is(await t.run(IN(`${shown} return ["#sound", ".closeup", "#did-1", "#install code", ".name"].filter(s => !shown(s));`)), [], "things that are missing");
  is(await t.run(IN(`q("#did-1").click(); return [q("#did-1").checked, w.getComputedStyle(q(".fill-1")).transitionProperty !== ""];`)), [true, true], "a box can be ticked");
  await t.until(`(w => /^(none|matrix\\(1, 0, 0, 1, 0, 0\\))$/.test(w.getComputedStyle(w.document.querySelector(".fill-1")).transform))($("frame").contentWindow)`);
  is(await t.run(IN(`q(".name").click(); return q("#overview").matches(":popover-open");`)), true, "the logo opens");
  is(await t.run(IN(OUT + " return bad;")), [], "layout");
  await shot("no-script");
});

test("an address that does not exist", async () => {
  await t.go(base + "not-there/at-all");
  await t.until(`document.readyState === "complete"`);
  is(await t.js(`[document.title, one("h1").textContent.replace(/\\s+/g, " "), getComputedStyle(document.body).backgroundColor]`), ["Page not found | Murmur", "Nothing here", LIME], "the page");
  is(await t.js(`document.documentElement.scrollWidth - document.documentElement.clientWidth`), 0, "sideways");
  await shot("not-found");
  if (site) is(site.log.filter(x => x.path.includes("not-there/at-all")).map(x => x.status), [404], "the answer of the server");
  await t.click("main a");
  await t.until(READY);
  is(await t.js("location.pathname"), new URL(base).pathname, "the way home");
});

const PAPER = `(() => {
  const parts = c => c.match(/[\\d.]+/g).map(Number);
  const behind = e => { for (; e; e = e.parentElement) { const [r, g, b, a = 1] = parts(getComputedStyle(e).backgroundColor); if (a === 1) return [r, g, b]; } return [255, 255, 255]; };
  return ["h1", ".offer > p", ".needs", ".go", "#limits dd", ".steps p", ".cmd code", ".copy", "#speed .intro", "#speed .small", ".mine b", ".sample dt", "#privacy td", ".doctor", ".jobs dd", ".credits p"].map(s => [s, parts(getComputedStyle(one(s)).color).slice(0, 3), behind(one(s))]);
})()`;
const colours = async () => { for (const [css, ink, paper] of await t.js(PAPER)) ok(contrast(ink, paper) >= 4.5, `${css} has a contrast of only ${contrast(ink, paper).toFixed(2)}`); };
test("light", async () => {
  await open();
  // Every check that looks at a picture is worth nothing if the browser gives empty ones
  const picture = pixels(await t.png()), inks = new Set();
  for (let x = 4; x < picture.width; x += 4) for (let y = 4; y < picture.height; y += 4) inks.add(picture.at(x, y).map(v => v >> 3).join());
  ok(inks.size > 8, `the pictures of this browser do not show the page: only ${inks.size} colours`);
  is(await t.js(`["body", ".opening"].map(s => getComputedStyle(one(s)).backgroundColor)`), [WHITE, LIME], "paper and band");
  await colours();
});
test("dark", async () => {
  await open();
  is(await t.js(`["body", ".opening"].map(s => getComputedStyle(one(s)).backgroundColor)`), [CHARCOAL, CHARCOAL], "paper and band");
  await colours();
  for (const id of ["main", "example", "does", "limits", "install", "speed", "text", "privacy", "help", "contribute", "credits"]) { await bring("#" + id); await drawn(); await wait(250); await shot("dark-" + id); }
  await glass();
}, "dark");
test("reduced motion: everything happens at once", async () => {
  await open();
  const moving = async what => is(await t.js(`document.getAnimations().filter(a => a.playState === "running" && a.effect.getComputedTiming().endTime > 100).length`), 0, "movements: " + what);
  await t.click(".name"); await moving("logo"); is(await t.js(SHEET), true, "the logo opens");
  await t.click("#open"); await moving("search"); is(await t.js(FINDING), true, "the search opens");
  await t.click("#open");
  await bring("#did-1", "center"); await t.click("#did-1"); await moving("tick"); is(await t.js(COUNT), "1 of 3 steps ticked", "the line");
  await bring("#word", "center"); await t.click("#turn"); await moving("word"); is(await t.js(`[$("giant").firstChild.data, all(".letters").length]`), ["dorogomilov", 0], "the word");
}, "calm");
test("forced colours: real boxes and visible shapes", async () => {
  await open();
  if (await t.run(`const e = document.createElement("p"); e.style.color = "rgb(1, 2, 3)"; document.body.append(e); const c = getComputedStyle(e).color; e.remove(); return c;`) === "rgb(1, 2, 3)") return missing("this browser only says that the colours are forced, and draws those of the page");
  is(await t.js(`[getComputedStyle($("did-1")).opacity, getComputedStyle(one(".box svg")).display]`), ["1", "none"], "the browser's own box");
  is(await t.js(`all(".long i").filter(e => getComputedStyle(e).backgroundColor === getComputedStyle(document.body).backgroundColor).length`), 0, "bars that cannot be seen");
  is(await t.js(`[".first svg", ".seam", ".giant-mark", ".name .mark"].filter(s => getComputedStyle(one(s)).fill !== getComputedStyle(document.body).color)`), [], "drawings that do not take the colour of the text");
  // The waves of the example keep their own two colours, so these must differ from each other
  ok(contrast(...await t.js(`(c => [c.fill, c.backgroundColor].map(x => x.match(/[\\d.]+/g).slice(0, 3).map(Number)))(getComputedStyle(one(".phrase svg")))`)) >= 3, "the waves of the example cannot be seen on their ground");
  for (const id of ["main", "example", "install", "speed"]) { await bring("#" + id); await shot("forced-" + id); }
}, "forced");

test("the printed page", async () => {
  await open();
  if (t.phone) missing("a real print: phones give none to a test"); else {
    let pdf;
    try { pdf = await t.pdf(); } catch (e) { cannot(e, "a real print"); }
    if (pdf) {
      is(pdf.toString("latin1", 0, 5), "%PDF-", "the print");
      if (given.out) fs.writeFileSync(path.join(given.out, "print.pdf"), pdf);
    }
  }
  is(await t.run(`let n = 0; for (const s of document.styleSheets) for (const r of s.cssRules) if (r.media && r.media.mediaText === "print") { r.media.mediaText = "all"; n++; } return n;`), 1, "rules for print");
  is(await t.js(`[".seam", ".giant-mark", ".find", ".copy", ".player", "#word", ".tick", ".links"].filter(s => getComputedStyle(one(s)).display !== "none")`), [], "things that make no sense on paper");
  is(await t.js(`[getComputedStyle(one(".closeup")).display, getComputedStyle(one(".top")).position]`), ["grid", "static"], "both words, and a header that stays at the top");
});

test("the Tab key reaches everything, and the focus can be seen", async () => {
  if (t.phone) return missing("the Tab key: a phone has none");
  await open();
  const seen = [];
  for (let i = 0; i < 90; i++) {
    await t.key(...t.tab);
    const stop = await t.js(`(e => {
      if (!e || e === document.body || e === document.documentElement) return null;
      const r = e.getBoundingClientRect(), c = getComputedStyle(e), bar = e.closest(".top, .skip") ? 0 : one(".top").getBoundingClientRect().bottom;
      const ring = parseFloat(c.outlineWidth) >= 2 && c.outlineStyle !== "none" || e.matches(".tick input") && getComputedStyle(e.parentNode).outlineStyle === "solid";
      return [e.id || e.className || e.getAttribute("href") || e.tagName, r.bottom > bar && r.top < innerHeight && r.right > 0 && r.left < innerWidth, ring, seen(e)];
      function seen(e) { const n = window.__stops ??= []; if (n.includes(e)) return true; n.push(e); return false; }
    })(document.activeElement)`);
    if (!stop || stop[3]) break;
    seen.push(stop);
    if (i === 0) await shot("first-stop");
  }
  is(seen.slice(0, 2).map(s => s[0]), ["skip", "name"], "the first stops");
  is(seen.filter(s => !s[1]).map(s => s[0]), [], "stops outside the window or behind the header");
  is(seen.filter(s => !s[2]).map(s => s[0]), [], "stops without a ring");
  const names = seen.map(s => s[0]);
  is(["open", "play", "seek", "did-1", "did-2", "did-3", "turn"].filter(x => !names.includes(x)), [], `not reached in ${seen.length} stops`);
  is(names.filter(x => x === "copy").length, 3, "buttons to copy, without the one that is folded away");
});

test("what the browser tells a screen reader", async () => {
  await open("");
  try { await t.spoken("h1"); } catch (e) { return cannot(e, "roles and names"); }
  const controls = [
    [".name", "button", "Murmur, features and contents"], ["#open", "button", "Search"], [".go", "link", "Install Murmur"], ["#play", "button", "Play the recording"],
    ["#seek", "slider", "Position in the recording"], [COPY, "button", "Copy the command irm"], ["#did-1", "checkbox", "I have done this"], ["#turn", "button", "Show what was read"],
  ];
  for (const [css, role, name] of controls) {
    await bring(css, "center");
    const got = await t.spoken(css);
    ok(got[0] === role && got[1].startsWith(name), `${css} is ${JSON.stringify(got)}, not ${JSON.stringify([role, name])}`);
  }
  // From the top of the page, far from most of them: a list of headings must not leave out what is not in view.
  // By way of another page, because a browser keeps the place in a page that is loaded again
  await t.go(base + "not-there/");
  await open("");
  is(await t.js(`all("main > section").filter(s => !s.querySelector("h1, h2")).map(s => s.id)`), [], "parts of the page without a heading");
  const count = await t.run(`let n = 0; for (const h of all("h1, h2, h3")) if (!h.closest("[hidden]")) h.dataset.test = n++; return n;`), lost = [];
  for (let i = 0; i < count; i++) {
    const [role, name] = await t.spoken(`[data-test="${i}"]`);
    if (role !== "heading" || !name) lost.push(await t.js(`one('[data-test="${i}"]').textContent`));
  }
  is(lost, [], "headings that a screen reader does not get from the top of the page");
  await search();
  const field = await t.spoken("#ask");
  is([field[0], field[1]], ["combobox", "Search this site"], "the field of the search");
});

test("a screen reader is not flooded, and words stay apart", async () => {
  await open();
  is(await t.js(`$("clock").matches('output:not([aria-live="off"]), [role="status"]:not([aria-live="off"]), [aria-live="polite"], [aria-live="assertive"]')`), false, "the clock beside the recording is a live region, so each of its changes may be said");
  ok(/second/.test(await t.js(`$("seek").getAttribute("aria-valuetext")`)), "the position in the recording has no unit before its first use");
  await search();
  await query("names");
  is(await t.js(`all("#hits a").filter(a => { const b = a.querySelector("b"), next = b.nextSibling; return next && !/^\\s/.test(next.textContent) && !/\\s$/.test(b.textContent) && getComputedStyle(next.nodeType === 1 ? next : a).display === "inline"; }).map(a => a.textContent.slice(0, 40))`), [], "results whose title runs into the next word");
});

console.log(`${browser.kind.name}, ${given.address || "the copy in this folder"}`);
const chosen = tests.filter(x => !given.only.length || given.only.some(part => x.name.includes(part)));
let version = "", over = false;
async function finish() {
  for (const { name } of chosen.slice(results.length)) results.push({ name, state: "FAILED", checks: 0, faults: [`not reached within ${given.minutes} minutes`], missing: [] });
  const count = s => results.filter(r => r.state === s).length, failed = count("FAILED");
  const end = `${browser.kind.name} (${version}): ${count("passed")} passed, ${failed} failed, ${count("not tested")} not tested`;
  console.log("\n" + end);
  if (given.out) fs.writeFileSync(path.join(given.out, "results.json"), JSON.stringify({ browser: browser.kind.name, version, address: base, results }, null, 2));
  if (process.env.GITHUB_STEP_SUMMARY) fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, `### ${end}\n\n${results.flatMap(r => [...r.faults.map(f => `- **failed**: ${r.name}: \`${f.replaceAll("`", "'")}\``), ...r.missing.map(m => `- not tested: ${r.name}: ${m}`)]).join("\n")}\n\n`);
  await Promise.race([browser.stop().catch(e => console.error("the browser did not end well: " + e.message)), wait(30_000)]);
  site?.close();
  process.exit(failed || !count("passed") ? 1 : 0);
}
setTimeout(() => { over = true; finish(); }, given.minutes * 60_000);

// The driver of the simulator sometimes loses its phone. That says nothing about the site, so the test gets one more try.
const LOST = /^(invalid session id|session not created|fetch failed|unknown error: $)/, tried = new Set();
for (let i = 0; i < chosen.length; i++) {
  const { name, run, look } = chosen[i];
  now = { name, look, checks: 0, faults: [], missing: [] };
  const start = Date.now();
  try {
    t = await browser.look(look);
    version ||= browser.version();
    await t.go(base + "not-there/");
    await t.run("localStorage.clear()");
    if (look === "light" || await t.js(`matchMedia("${proof(look)}").matches`)) await run();
    else if (browser.kind.follows?.includes(look)) ok(false, "this browser did not follow the wish to look like this, although it can");
    else missing(await t.js(known(look)) ? "this browser could not be told to look like this" : "this browser does not know this wish, so nobody can have it here");
  } catch (e) {
    if (browser.kind.late && LOST.test(e.message) && !tried.has(name)) {
      console.log(`           the driver lost the phone (${e.message.trim()}), once more: ${name}`);
      tried.add(name);
      await browser.again();
      if (over) break;
      i--;
      continue;
    }
    now.faults.push("stopped: " + e.message);
    await shot("stopped").catch(() => {});
    if (/crashed|invalid session/.test(e.message)) await browser.again();   // the other tests can still say something
  }
  if (over) break;
  if (t?.scripted?.length) missing(`a finger on ${[...new Set(t.scripted.splice(0))].join(", ")}: the simulator did not bring it to the page, so a script did it`);
  now.seconds = Math.round((Date.now() - start) / 100) / 10;
  now.state = now.faults.length ? "FAILED" : now.checks ? "passed" : "not tested";
  results.push(now);
  console.log(`${now.state.padEnd(10)} ${name}  (${now.checks} checks, ${now.seconds} s)`);
  for (const f of now.faults) console.log("           " + f);
  for (const m of now.missing) console.log("           not tested: " + m);
}
if (!over) await finish();
