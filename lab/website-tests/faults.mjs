/* Do the tests notice anything? Puts one fault at a time into a copy of the website, and runs the test that should see it.
     node faults.mjs [--browser chrome-bridge] [PART...]
   The last ones are for listen.mjs, with the stand-in for a screen reader. A fault counts as noticed only if its test says something that it does not say about the untouched site. */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { DOCS } from "./serve.mjs";

const { values: { browser }, positionals: only } = parseArgs({ allowPositionals: true, options: { browser: { type: "string", default: "chrome-bridge" } } });
const PAGE = "index.html", STYLE = "style.css", SCRIPT = "site/page.js";
// [what is wrong, file, text, the text that takes its place, test]
const FAULTS = [
  ["the script ends with an error", SCRIPT, "named();\nsearch.hidden = false;", "named();\nsearch.hidden = false;\nnothing.here();", "the page loads"],
  ["the font is not there", STYLE, 'url("site/instrument-sans.woff2")', 'url("site/instrument.woff2")', "the page loads"],
  ["the answers about computers come last", SCRIPT, '.closest(".fit") ? 3 : 1.5', '.closest(".fit") ? .1 : 1.5', "the search finds"],
  ["slips of the finger find nothing", SCRIPT, "const most = q.length > 7 ? 2 : 1;", "const most = -1;", "the search finds"],
  ["Enter does nothing", SCRIPT, "if (find) enter(); else entered = ask.value;", "entered = ask.value;", "leads to its place"],
  ["the / key does nothing", SCRIPT, 'e.key === "/" && key', 'e.key === "?" && key', "works with the keyboard"],
  ["Escape loses the focus", SCRIPT, "draw(); } else shut(true);", "draw(); } else shut();", "works with the keyboard"],
  ["a list that failed is not mentioned", SCRIPT, "} else if (typed && failed) {", "} else if (typed && failed && 0) {", "its list does not come"],
  ["the logo opens nothing", STYLE, "@supports not selector(:popover-open)", "@supports selector(:popover-open)", "the logo opens"],
  ["the copy lacks a letter", SCRIPT, "writeText(code.textContent)", "writeText(code.textContent.slice(1))", "copying"],
  ["the copy icon never becomes a tick", STYLE, ".on > .swap > :last-child { opacity: 1; }", "", "copying"],
  ["the ring does not grow", STYLE, "{ stroke-dasharray: .75 1; }", "{ stroke-dasharray: .25 1; }", "copying"],
  ["ticks are forgotten", SCRIPT, 'kept.set("murmur-steps",', 'kept.set("murmur-step",', "the three steps"],
  ["the last piece of the mark stays empty", STYLE, ".install:has(#did-1:checked):has(#did-2:checked):has(#did-3:checked) .block { transform: none; }", ".none { transform: none; }", "the three steps"],
  ["a line stands under a right letter", SCRIPT, "[wrote]: [1, 6, 8]", "[wrote]: [1, 6, 7]", "the wrong word"],
  ["the recording is not there", PAGE, 'src="site/kennedy-1961.mp3"', 'src="site/kennedy-1962.mp3"', "the recording"],
  ["the glass is too clear to read on", STYLE, "--g-tint: rgb(247 249 245 / .76)", "--g-tint: rgb(247 249 245 / .1)", "glass: blurred"],
  ["without glass the sheets are clear", STYLE, "--g-solid: var(--white);", "--g-solid: transparent;", "the fallback"],
  ["a text is wider than a phone", STYLE, ".steps p { max-width: 40rem; }", ".steps p { min-width: 40rem; }", "no sideways"],
  ["a button is too low for a finger", STYLE, ".turn { min-height: 44px; padding: .4rem 1rem;", ".turn { min-height: 0; padding: 0 1rem;", "with a finger"],
  ["the search is shown although it cannot work", PAGE, 'id="find" hidden', 'id="find"', "without scripts"],
  ["the way home from a wrong address is wrong", "404.html", '<a href="/Murmur/">home page', '<a href="/">home page', "does not exist"],
  ["dark text on dark paper", STYLE, "    --ink: var(--white);", "    --ink: #4a4f4b;", "dark"],
  ["things move although a person wants no motion", SCRIPT, 'matchMedia("(prefers-reduced-motion: reduce)").matches', "false", "reduced motion"],
  ["buttons are printed", STYLE, "  .copy, .player, nav,", "  nav,", "printed"],
  ["the focus cannot be seen", STYLE, ":focus-visible { outline: 3px solid currentColor; outline-offset: 3px; }", ":focus-visible { outline: 0; }", "the Tab key"],
  ["the logo has no name", PAGE, ' aria-label="Murmur, features and contents"', "", "tells a screen reader"],
  ["the field of the search has no name", PAGE, '<label class="unseen" for="ask">Search this site</label>', "", "listening"],
  ["the number of results is not said", SCRIPT, 'answer.sum + (answer.sum > 1 ? " results" : " result")', '""', "listening"],
  ["a box does not say its step", PAGE, 'id="did-1" aria-describedby="step-1"', 'id="did-1"', "listening"],
  ["a file from another host", PAGE, '<meta charset="utf-8">', '<meta charset="utf-8"><link rel="icon" href="https://example.com/x.png"><img src="https://example.com/x.png" alt="">', "the page loads"],
  ["the recording is loaded before anybody asks for it", PAGE, 'preload="none"', 'preload="auto"', "the page loads"],
  ["a visit alone sets a cookie", SCRIPT, '"use strict";', '"use strict";\ndocument.cookie = "seen=1";', "the page loads"],
  ["a visit alone keeps something", SCRIPT, "restore();\n\n/* The recording */", 'restore();\nlocalStorage.setItem("seen", "1");\n\n/* The recording */', "the page loads"],
  ["a found place lies behind the header", STYLE, "scroll-padding-top: calc(var(--bar) + 1rem);", "scroll-padding-top: 0;", "leads to its place"],
  ["Pause does not stop the recording", SCRIPT, "if (!on) return sound.pause();", "if (!on) return;", "the recording"],
  ["the clock stands still", SCRIPT, 'clock.textContent = place.toFixed(1) + " s";', 'clock.textContent = "11.0 s";', "the recording"],
  ["cleared ticks stay in the browser", SCRIPT, 'now === "000" ? "" : now', "now", "the three steps"],
  ["the button to try again is missing", SCRIPT, 'textContent: "Try again"', 'textContent: "Try again", hidden: true', "its list does not come"],
  ["no glass in a browser that does not know every wish", STYLE, "@media (prefers-reduced-transparency: reduce), (prefers-contrast: more), (forced-colors: active) {\n  .pane", "@media not all and (prefers-reduced-transparency: no-preference), (prefers-contrast: more), (forced-colors: active), all {\n  .pane", "glass: blurred"],
  ["the glass is not blurred", STYLE, "backdrop-filter: blur(16px) saturate(1.35) contrast(.45) brightness(1.3); }", "backdrop-filter: none; }", "glass: blurred"],
  ["glass although a person wants less transparency", STYLE, "@media (prefers-reduced-transparency: reduce), (prefers-contrast: more)", "@media (prefers-contrast: more)", "asks for less: solid"],
  ["the boxes cannot be seen in forced colours", STYLE, "  .tick input { opacity: 1; }\n", "", "forced colours"],
  ["the Tab key does not reach the word", PAGE, 'id="turn"', 'id="turn" tabindex="-1"', "the Tab key"],
  ["a heading is only a bold text", PAGE, '<h2 class="k-wh">What it does</h2>', '<p class="k-wh"><b>What it does</b></p>', "tells a screen reader"],
  ["the tick is not said", STYLE, ".tick input { position: absolute;", ".tick input { display: none; position: absolute;", "listening"],
  ["the position in the recording has no name", PAGE, ' aria-label="Position in the recording"', "", "tells a screen reader"],
];

const work = fs.mkdtempSync(path.join(os.tmpdir(), "website-faults-")), docs = path.join(work, "docs"), here = path.dirname(fileURLToPath(import.meta.url));
const LISTEN = "listening";
function run(parts) {
  const out = path.join(work, "out");
  fs.rmSync(out, { recursive: true, force: true });
  const what = parts.includes(LISTEN) ? ["listen.mjs", "--reader", "stand-in"] : ["test.mjs", "--browser", browser, ...parts.flatMap(p => ["--only", p])];
  const r = spawnSync(process.execPath, [path.join(here, what[0]), ...what.slice(1), "--docs", docs, "--out", out, "--minutes", "8"], { encoding: "utf8", timeout: 9 * 60_000, windowsHide: true });
  try { return JSON.parse(fs.readFileSync(path.join(out, "results.json"), "utf8")).results; } catch { throw new Error("the tests did not finish: " + r.stdout + r.stderr); }
}
let missed = 0;
try {
  const chosen = FAULTS.filter(f => !only.length || only.some(part => f[0].includes(part)));
  fs.cpSync(DOCS, docs, { recursive: true });
  const parts = [...new Set(chosen.map(f => f[4]))], clean = new Set();
  for (const some of [parts.filter(p => p !== LISTEN), parts.filter(p => p === LISTEN)]) if (some.length) for (const r of run(some)) r.faults.forEach(f => clean.add(f));
  console.log(`The untouched site: ${clean.size} faults${[...clean].map(f => "\n  " + f).join("")}\n`);
  for (const [what, file, text, instead, part] of chosen) {
    const name = path.join(docs, file), good = fs.readFileSync(name, "utf8").replaceAll("\r\n", "\n");
    if (good.split(text).length !== 2) throw new Error(`"${what}": its text must be in ${file} exactly once. Change faults.mjs to fit the website.`);
    fs.writeFileSync(name, good.replace(text, () => instead));
    const said = run([part]).flatMap(r => r.faults).filter(f => !clean.has(f));
    fs.writeFileSync(name, good);
    if (!said.length) missed++;
    console.log(`${said.length ? "noticed" : "MISSED "}  ${what}${said.length ? `\n         ${said[0].slice(0, 200)}` : ""}`);
  }
  console.log(`\n${chosen.length - missed} of ${chosen.length} faults noticed`);
} finally { fs.rmSync(work, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 }); }
process.exitCode = missed ? 1 : 0;
