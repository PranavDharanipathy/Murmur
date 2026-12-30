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
setTimeout(() => { console.log("over time"); process.exit(1); }, 40 * 60_000);
const $ = (p, ...a) => { const r = spawnSync(p, a, { encoding: "utf8", timeout: 90_000, maxBuffer: 1e8 }); return (r.stdout || "") + (r.stderr || ""); };
const busy = () => { console.log(`--- ${Math.round((Date.now() - start) / 1000)} s, load ${os.loadavg().map(x => x.toFixed(0))}`); console.log($("ps", "-Aro", "%cpu,comm").split("\n").slice(0, 9).map(l => l.slice(0, 5) + " " + l.slice(6).split("/").pop()).join(" | ")); };
console.log($("sw_vers"), $("xcrun", "simctl", "list", "runtimes"));
const site = await serve();
const phones = JSON.parse($("xcrun", "simctl", "list", "devices", "available", "--json")).devices;
const act = (...actions) => ({ actions: [{ type: "pointer", id: "f", parameters: { pointerType: "touch" }, actions }] });
const LOG = `window.__log = []; for (const k of ["touchstart", "touchend", "touchcancel", "touchmove", "click", "contextmenu", "keydown"]) addEventListener(k, e => __log.push(k), true);`;
const PLAIN = "data:text/html,<meta name=viewport content='width=device-width'><button id=b style='font-size:40px;margin:60px'>Button</button>";
for (const runtime of Object.keys(phones).filter(r => /iOS/.test(r) && phones[r].length).sort().reverse().filter(r => /26-[245]$/.test(r))) {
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
    const tap = (x, y) => act({ ...point, x, y }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 });
    const events = code => $("osascript", "-e", 'tell application "Simulator" to activate', "-e", 'delay 0.1', "-e", 'tell application "System Events" to ' + code).trim();
    const NOW = LOG.replace("__log.push(k)", "__log.push(k + '@' + Math.round(performance.now()))");
    for (let round = 0; round < 2; round++) for (const [name, flush] of [
      ["nothing", null],
      ["a move", () => t.ask("POST", "/actions", act({ ...point, x: 5, y: 5 }))],
      ["shift by the driver", () => t.key("Shift")],
      ["a letter by the driver", () => t.key("x")],
      ["release", () => t.ask("DELETE", "/actions")],
      ["shift on the Mac", () => console.log("   ", events("key code 56") || "sent")],
      ["a click on the title of the simulator", () => console.log("   ", events('click menu item "Trigger Screenshot" of menu "Device" of menu bar 1 of process "Simulator"') || "sent")],
      ["the last corner", (box, w, h) => t.ask("POST", "/actions", tap(w - 1, h - 1))],
      ["down only", null], ["two pointers", null], ["a second tap at once", box => t.ask("POST", "/actions", tap(...box))],
    ]) {
      try {
        await t.go(PLAIN); await wait(1200); await t.run(NOW);
        const [x, y, w, h] = await t.js('(r => [r.x + r.width / 2, r.y + r.height / 2, innerWidth, innerHeight].map(Math.round))(one("#b").getBoundingClientRect())');
        const from = await t.js("Math.round(performance.now())");
        if (name === "down only") await t.ask("POST", "/actions", act({ ...point, x, y }, { type: "pointerDown", button: 0 }));
        else if (name === "two pointers") await t.ask("POST", "/actions", { actions: [tap(x, y).actions[0], { ...tap(w - 1, h - 1).actions[0], id: "g" }] });
        else await t.click("#b");
        await wait(100);
        let line = name + " | from " + from + " | " + await t.js("__log.join(' ')");
        if (flush) { await flush([x, y], w, h); await wait(500); line += " | after: " + await t.js("__log.join(' ')"); }
        await wait(700);
        console.log(line + " | at the end: " + await t.js("__log.length"));
      } catch (e) { console.log(name, "|", e.message.slice(0, 160)); }
    }
    // What a click by a script can do here
    await t.go(site.base); await wait(2000);
    await t.run('one("#open").click()'); await wait(1000); b.screen(path.join(out, runtime.split(".").pop() + "-script.png"));
    console.log("by a script:", await t.js('[document.documentElement.className, document.activeElement.id, visualViewport.height, innerHeight].join()'));
    await t.run('one("#ask").focus()'); try { await t.type("#ask", "murmur"); } catch (e) { console.log(e.message); } await wait(1000); b.screen(path.join(out, runtime.split(".").pop() + "-typed.png"));
    console.log("typed:", await t.js('[one("#ask").value, visualViewport.height, innerHeight, document.querySelectorAll("#hits a").length].join()'));
    await t.run('one("#open").click(); one("#sound").muted = true; one("#play").click()'); await wait(3000);
    console.log("sound:", await t.js('[one("#sound").currentTime, one("#sound").paused, one("#mute").textContent].join()'));
  } catch (e) { console.log("failed:", e.message.slice(0, 300)); }
  await Promise.race([b?.stop().catch(() => {}), wait(20_000)]);
  $("killall", "safaridriver");
}
process.exit(0);
