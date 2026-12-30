// TEMPORARY: why does a tap on the simulator never become a click? node try.mjs iphone OUT
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { launch } from "./browsers.mjs";
import { serve } from "./serve.mjs";
import { wait } from "./webdriver.mjs";
const out = process.argv[3], start = Date.now();
fs.mkdirSync(out, { recursive: true });
setTimeout(() => { console.log("over time"); process.exit(1); }, 28 * 60_000);
const $ = (p, ...a) => { const r = spawnSync(p, a, { encoding: "utf8", timeout: 90_000, maxBuffer: 1e8 }); return (r.stdout || "") + (r.stderr || ""); };
const busy = () => { console.log(`--- ${Math.round((Date.now() - start) / 1000)} s, load ${os.loadavg().map(x => x.toFixed(0))}`); console.log($("ps", "-Aro", "%cpu,comm").split("\n").slice(0, 9).map(l => l.slice(0, 5) + " " + l.slice(6).split("/").pop()).join(" | ")); };
console.log($("sw_vers"), $("xcrun", "simctl", "list", "runtimes"));
const site = await serve(), options = { port: site.port }, b = await launch("iphone", options);
busy();
const t = await b.look("light");
console.log(b.version());
t.slow = false;
const LOG = `window.__log = []; for (const k of ["touchstart", "touchend", "touchcancel", "pointerdown", "pointerup", "pointercancel", "click", "contextmenu", "selectionchange", "gesturestart"]) addEventListener(k, e => __log.push([Math.round(performance.now()), k, e.target.id || e.target.className?.baseVal || e.target.className || e.target.nodeName, e.touches?.[0] ? [Math.round(e.touches[0].clientX), Math.round(e.touches[0].clientY)] : ""].join(" ")), true);`;
const PLAIN = "data:text/html,<meta name=viewport content='width=device-width'><button id=b style='font-size:40px;margin:60px'>Button</button>";
for (let round = 0; round < 7; round++) {
  busy();
  for (const [name, url, css] of [["plain", PLAIN, "#b"], ["page", site.base, ".name"]]) {
    await t.go(url); await wait(1500);
    const box = await t.js(`(r => [r.x + r.width / 2, r.y + r.height / 2])(one("${css}").getBoundingClientRect())`);
    for (const [how, act] of [
      ["element click", () => t.click(css)],
      ["touch", () => t.press(...box)],
      ["touch 60 ms", () => t.ask("POST", "/actions", { actions: [{ type: "pointer", id: "f", parameters: { pointerType: "touch" }, actions: [{ type: "pointerMove", duration: 0, x: Math.round(box[0]), y: Math.round(box[1]) }, { type: "pointerDown", button: 0 }, { type: "pause", duration: 60 }, { type: "pointerUp", button: 0 }] }] })],
      ["mouse", () => t.ask("POST", "/actions", { actions: [{ type: "pointer", id: "m", parameters: { pointerType: "mouse" }, actions: [{ type: "pointerMove", duration: 0, x: Math.round(box[0]), y: Math.round(box[1]) }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }] }] })],
    ]) {
      await t.run(LOG);
      const began = Date.now();
      try { await act(); } catch (e) { console.log(name, how, e.message.slice(0, 150)); continue; }
      const took = Date.now() - began;
      await wait(900);
      console.log(name, "|", how, "|", took, "ms |", await t.js("__log.join('; ')"));
    }
  }
  if (round === 0) { b.screen(path.join(out, "screen.png")); await t.png(path.join(out, "driver.png")); }
  await wait(60_000);
}
process.exit(0);
