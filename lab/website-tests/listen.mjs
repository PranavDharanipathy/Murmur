/* Goes through the page with a real screen reader and compares what it says with what the page means.
     node listen.mjs --reader nvda|voiceover|orca|stand-in [--address https://...] [--out FOLDER]
   NVDA reads in Edge, VoiceOver in Safari, Orca in Firefox. A screen reader takes over the whole computer, its keys and its
   windows, so the real ones start only on a machine that is thrown away (CI is set there). */
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { front, picture } from "./desktop.mjs";
import { parseArgs } from "node:util";
import { DOCS, serve } from "./serve.mjs";
import { wait } from "./webdriver.mjs";

const { values: given } = parseArgs({ options: {
  reader: { type: "string" }, address: { type: "string", default: "" }, docs: { type: "string", default: DOCS }, out: { type: "string", default: "" }, minutes: { type: "string", default: "10" },
} });
const EDGE = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", TITLE = "Murmur: free speech to text on your own computer";
const READERS = { nvda: "win32", voiceover: "darwin", orca: "linux", "stand-in": process.platform };
if (READERS[given.reader] !== process.platform) throw new Error(`"${given.reader}" is not a screen reader for this system`);
if (given.reader !== "stand-in" && !process.env.CI) throw new Error("a real screen reader would take over this computer. Use --reader stand-in");

const site = given.address ? null : await serve({ docs: given.docs }), base = site ? site.base : new URL(given.address).href.replace(/\/?$/, "/");
const page = await (await fetch(base)).text();
if (given.out) fs.mkdirSync(given.out, { recursive: true });
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "website-listen-"));
let child, reader;
const faults = [], done = [];           // done: [what was tried, what was heard]

// Starts the browser as a person would, without any driver: a driver would keep the keys away
async function begin() {
  if (given.reader === "stand-in") {
    reader = await (await import("./stand-in.mjs")).standIn({ address: given.address });
    return reader.open(base);
  }
  const guidepup = await import("./screen-readers/node_modules/@guidepup/guidepup/lib/index.js");
  const { nvda, voiceOver, orca, macOSActivate } = guidepup.default ?? guidepup;
  if (given.reader === "nvda") child = spawn(EDGE, ["--no-first-run", "--no-default-browser-check", "--mute-audio", "--start-maximized", "--force-renderer-accessibility", "--user-data-dir=" + profile, base], { stdio: "ignore" });
  if (given.reader === "orca") {
    // Without the windows that greet a new profile: they would lie over the page
    fs.writeFileSync(path.join(profile, "user.js"), [["browser.aboutwelcome.enabled", false], ["browser.preonboarding.enabled", false], ["termsofuse.bypassNotification", true], ["browser.shell.checkDefaultBrowser", false], ["datareporting.policy.dataSubmissionEnabled", false], ["accessibility.force_disabled", -1]].map(([k, v]) => `user_pref("${k}", ${v});`).join("\n"));
    child = spawn("firefox", ["--new-instance", "--profile", profile, base], { stdio: "ignore", env: { ...process.env, GNOME_ACCESSIBILITY: "1" } });
  }
  if (given.reader === "voiceover") spawnSync("open", ["-a", "Safari", base], { timeout: 60_000 });
  if (site) for (const end = Date.now() + 60_000; !site.log.some(x => x.path.endsWith("/page.js")); await wait(100)) if (Date.now() > end) throw new Error("the browser did not open the page");
  await wait(3000);                     // the window has to be there; nothing tells us when
  reader = { nvda, voiceover: voiceOver, orca }[given.reader];
  await reader.start({ capture: true, ...(given.reader === "nvda" && { settings: { general: { loggingLevel: "IO" } } }) });
  if (given.reader === "nvda") console.log("in front: " + front("msedge", TITLE));
  if (given.reader === "voiceover") await macOSActivate("Safari");
  if (given.reader === "orca") spawnSync("xdotool", ["search", "--sync", "--onlyvisible", "--class", "firefox", "windowfocus"], { timeout: 20_000 });
}
// Does something and gives all that was said since
async function hear(what, act) {
  if (given.reader === "voiceover" && /^(waits|types|Space)/.test(what)) return follow(what, act);
  const before = (await reader.spokenPhraseLog()).length;
  await act();
  const heard = (await reader.spokenPhraseLog()).slice(before).join(" | ");
  done.push([what, heard]);
  return heard;
}
// VoiceOver tells only its last sentence. So where several come after each other, it is asked again and again.
async function follow(what, act) {
  const heard = [], start = Date.now();
  const say = () => spawnSync("osascript", ["-e", 'tell application "VoiceOver" to return content of last phrase'], { encoding: "utf8", timeout: 5000 }).stdout.trim();
  let last = say();
  await act();
  while (Date.now() - start < 4000) {
    const now = say();
    if (now && now !== last) heard.push(now);
    last = now;
    await wait(30);
  }
  done.push([what, heard.join(" | ")]);
  return heard.join(" | ");
}
const press = key => hear(key, () => reader.press(key, { capture: given.reader !== "voiceover" || key !== "Space" }));
const all = (text, capture) => hear(`types "${text}"`, () => reader.type(text, { capture }));
// All but the last letter as slowly as somebody who listens to each. After the last one VoiceOver is followed closely.
const type = async text => given.reader !== "voiceover" ? all(text, true) : [await hear(`slowly types "${text.slice(0, -1)}"`, () => reader.type(text.slice(0, -1), { capture: true })), await all(text.at(-1), false)].join(" | ");
// What comes a moment later, such as the number of results
const later = ms => hear("waits", () => reader.capture(() => wait(ms), { capture: true }));
const tab = () => press(given.reader === "voiceover" ? "Alt+Tab" : "Tab");      // in Safari, Tab alone passes over links and buttons
const ok = (yes, what) => { if (!yes) faults.push(what); };
const plain = s => s.replace(/&nbsp;/g, " ").toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
const says = (heard, text) => plain(heard).includes(plain(text));
const BUTTON = /button/i, BOX = /(check|tick) ?box/i, OFF = /\b(not |un)(checked|ticked)/i, ON = /(^|[^n]\b)(?<!not )(checked|ticked)/i;

async function go() {
  // Into the page: its first stop is the link that leads past the header
  let heard = "";
  for (let i = 0; i < 15 && !says(heard, "Skip to content"); i++) {
    heard = await tab();
    // VoiceOver may already stand on the first stop when it starts
    if (given.reader === "voiceover" && !i && says(heard, "features and contents")) heard = await press("Alt+Shift+Tab");
  }
  if (given.out) picture(path.join(given.out, "desktop.png"));
  if (!says(heard, "Skip to content")) throw new Error("did not get into the page: heard no “Skip to content”");
  ok(/link/i.test(heard), `“Skip to content” is not called a link: ${heard}`);

  // Controls
  heard = await tab();
  ok(says(heard, "features and contents") && BUTTON.test(heard), `the logo is not a button with a name: ${heard}`);
  for (let i = 0; i < 8 && !(says(heard, "Search") && BUTTON.test(heard)); i++) heard = await tab();
  if (!(says(heard, "Search") && BUTTON.test(heard))) throw new Error("the button of the search was not heard");

  // The search
  heard = [await press("Enter"), await later(500)].join(" | ");
  ok(says(heard, "Search this site"), `the field of the search has no name: ${heard}`);
  heard = [await type("mac"), await later(1500)].join(" | ");
  ok(says(heard, "Will it run on your computer"), `the first result is not read: ${heard}`);
  ok(/\b1 result/i.test(heard), `the number of results is not said: ${heard}`);
  // Not with Escape: in a field, NVDA takes the first one for itself
  for (const _ of "mac") await press("Backspace");
  heard = [await type("names"), await later(1500)].join(" | ");
  ok(/\b\d+ results/i.test(heard), `the number of results is not said: ${heard}`);
  const first = heard;
  heard = [await press("ArrowDown"), await later(500)].join(" | ");
  ok(plain(heard).length > 5 && !says(first, heard), `the next result is not read: ${heard}`);
  await press("ArrowUp");
  heard = [await press("Enter"), await later(500)].join(" | ");
  ok(says(heard, "Expect certain names"), `Enter does not lead to the result, or it is not read: ${heard}`);

  // A step: found by the search, then the button to copy and the box
  for (let i = 0; i < 30 && !(says(heard, "Copy the command") && BUTTON.test(heard)); i++) heard = await tab();
  ok(says(heard, "Copy the command irm") && BUTTON.test(heard), `the button to copy has no name: ${heard}`);
  heard = await tab();
  ok(says(heard, "I have done this") && BOX.test(heard) && OFF.test(heard), `the box of the first step is not read as an empty box: ${heard}`);
  ok(says(heard, "Install the program"), `the box does not say which step it belongs to: ${heard}`);
  heard = [await press("Space"), await later(1000)].join(" | ");
  ok(ON.test(heard.replace(/\d of 3 steps ticked/gi, "")), `the tick is not said: ${heard}`);
  ok(says(heard, "1 of 3 steps ticked"), `the count of the steps is not said: ${heard}`);

  // Headings, from the place of the box to the end, and links on the way back
  const bare = s => s.replace(/<[^>]*>/g, " ").replace(/\s+/g, " ").trim();
  const rest = [...page.slice(page.indexOf('id="download-model"'), page.indexOf("</html>")).matchAll(/<h([1-3])\b[^>]*>(.*?)<\/h\1>/gs)].map(m => [m[1], bare(m[2])]);
  let lost = 0;
  for (let at = 0, i = 0; at < rest.length && i < rest.length + 3; i++) {
    heard = await hear("next heading", () => reader.nextHeading({ capture: true }));
    // Sometimes only the hint after the heading is caught. Then back and once more, to hear the heading itself.
    if (given.reader === "voiceover" && /^You are currently on [^.]*\.$/.test(heard)) {
      await hear("previous heading", () => reader.previousHeading({ capture: true }));
      heard = await hear("next heading again", () => reader.nextHeading({ capture: true }));
    }
    const found = rest.findIndex(([, text], k) => k >= at && says(heard, text));
    if (found < 0) { if (++lost > 2) break; continue; }
    for (const [, text] of rest.slice(at, found)) faults.push(`the heading “${text}” is passed over`);
    ok(new RegExp(`heading\\W*(level\\W*)?${rest[found][0]}\\b`, "i").test(heard), `the level of a heading is not ${rest[found][0]}: ${heard}`);
    at = found + 1;
    if (at === rest.length) lost = -1;
  }
  ok(lost === -1, `not all of the ${rest.length} headings were heard`);
  for (let i = 0; i < 3; i++) {
    heard = await hear("next link", () => reader.nextLink({ capture: true }));
    ok(/link/i.test(heard) && plain(heard.replace(/link/gi, "")).length > 2 && !/https?:/.test(heard), `a link without a name: ${heard}`);
  }
}

let version = "";
const clock = setTimeout(() => { faults.push(`not finished within ${given.minutes} minutes`); finish(); }, given.minutes * 60_000);
async function finish() {
  clearTimeout(clock);
  const name = reader ? `${reader.name} ${version || reader.version}` : given.reader;
  const text = [`${name}, ${os.type()} ${os.release()}`, ...done.map(([what, heard]) => `${what}\n    ${heard || "(nothing)"}`)].join("\n");
  if (given.out) fs.writeFileSync(path.join(given.out, `spoken-${given.reader}.txt`), text + "\n");
  console.log(text);
  if (given.out) fs.writeFileSync(path.join(given.out, "results.json"), JSON.stringify({ browser: name, address: base, results: [{ name: "listening", faults }] }, null, 2));
  const end = `${name}: ${faults.length ? faults.length + " failed" : "passed"}`;
  console.log(`\n${end}${faults.map(f => "\n  FAILED: " + f).join("")}`);
  if (process.env.GITHUB_STEP_SUMMARY) fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, `### ${end}\n\n${faults.map(f => `- **failed**: ${f.replaceAll("`", "'")}\n`).join("")}\n`);
  if (given.reader === "nvda" && given.out) try { fs.copyFileSync(path.join(os.tmpdir(), "nvda.log"), path.join(given.out, "nvda.log")); } catch { console.log("no log of NVDA"); }
  await Promise.race([Promise.resolve(reader?.stop()).catch(() => {}), wait(20_000)]);
  child?.kill();
  site?.close();
  try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch { /* the browser still holds it; the machine is thrown away */ }
  process.exit(faults.length ? 1 : 0);
}
try { await begin(); await go(); } catch (e) { faults.push("stopped: " + (e.stack || e) + (e.cause ? `, because ${e.cause}` : "")); }
await finish();
