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
const site = await serve();
const phones = JSON.parse($("xcrun", "simctl", "list", "devices", "available", "--json")).devices;
const act = (...actions) => ({ actions: [{ type: "pointer", id: "f", parameters: { pointerType: "touch" }, actions }] });
const LOG = `window.__log = []; for (const k of ["touchstart", "touchend", "touchcancel", "touchmove", "click", "contextmenu", "keydown"]) addEventListener(k, e => __log.push(k), true);`;
const PLAIN = "data:text/html,<meta name=viewport content='width=device-width'><button id=b style='font-size:40px;margin:60px'>Button</button>";
for (const runtime of Object.keys(phones).filter(r => /iOS/.test(r) && phones[r].length).sort().reverse()) {
  const phone = phones[runtime].filter(d => d.name.startsWith("iPhone")).sort((a, b) => a.name.length - b.name.length)[0];
  if (!phone) continue;
  let b;
  try {
    console.log("=====", runtime, phone.name); busy();
    $("xcrun", "simctl", "shutdown", "all");
    console.log($("xcrun", "simctl", "bootstatus", phone.udid, "-b").split("\n").length, "lines of booting");
    b = await launch("iphone", { port: site.port, udid: phone.udid }); busy();
    const t = await b.look("light"); t.slow = false;
    console.log(b.version());
    const point = { type: "pointerMove", duration: 0 };
    for (const [name, flush] of [
      ["nothing", null], ["nothing", null], ["nothing", null],
      ["a move", box => t.ask("POST", "/actions", act({ ...point, x: 5, y: 5 }))],
      ["shift", () => t.key("Shift")],
      ["release", () => t.ask("DELETE", "/actions")],
      ["the last corner", (box, w, h) => t.ask("POST", "/actions", act({ ...point, x: w - 1, y: h - 1 }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }))],
      ["one slow tap", null],
    ]) {
      try {
        await t.go(PLAIN); await wait(1200); await t.run(LOG);
        const [x, y, w, h] = await t.js('(r => [r.x + r.width / 2, r.y + r.height / 2, innerWidth, innerHeight].map(Math.round))(one("#b").getBoundingClientRect())');
        if (name === "one slow tap") await t.ask("POST", "/actions", act({ ...point, x, y }, { type: "pointerDown", button: 0 }, { type: "pause", duration: 100 }, { type: "pointerUp", button: 0 }, { type: "pause", duration: 100 }, { ...point, x: x + 1, y }));
        else await t.click("#b");
        const at = [];
        for (let i = 0; i < 6; i++) { await wait(100); at.push(await t.js("__log.join()")); }
        let line = name + " | " + [...new Set(at)].join(" -> ");
        if (flush) { await flush([x, y], w, h); await wait(700); line += " | after: " + await t.js("__log.join()"); }
        console.log(line);
      } catch (e) { console.log(name, "|", e.message.slice(0, 160)); }
    }
  } catch (e) { console.log("failed:", e.message.slice(0, 300)); }
  await Promise.race([b?.stop().catch(() => {}), wait(20_000)]);
  $("killall", "safaridriver");
}
process.exit(0);
