// TEMPORARY: experiments on the machines. node try.mjs android|safari OUT
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { BROWSERS, launch } from "./browsers.mjs";
import { serve } from "./serve.mjs";
import { wait } from "./webdriver.mjs";
const [, , which, out] = process.argv;
fs.mkdirSync(out, { recursive: true });
setTimeout(() => { console.log("over time"); process.exit(1); }, 9 * 60_000);
const site = await serve(), $ = (p, ...a) => { const r = spawnSync(p, a, { encoding: "utf8", timeout: 60_000, maxBuffer: 1e8 }); return (r.stdout || "") + (r.stderr || ""); };
if (which === "android") {
  console.log($("adb", "shell", "dumpsys", "package", "com.android.chrome").match(/versionName=.*/g));
  const css = t => `const s = document.createElement("style"); s.textContent = ${JSON.stringify(t)}; document.head.append(s);`;
  const V = {
    "as it is": "",
    "no blur": css(".glass::before,.glass i::before{backdrop-filter:none!important;-webkit-backdrop-filter:none!important}"),
    "blur only 16": css(".glass::before{backdrop-filter:none!important}"),
    "only blur, no colour filters": css(".glass::before{backdrop-filter:blur(2px)!important}.glass i::before{backdrop-filter:blur(16px)!important}"),
    "no movement of the sheet": css("#overview,#overview *,#overview *::before{transition:none!important}"),
    "no overlay transition": css("#overview{transition:none!important}"),
    "no scale": css("#overview .glass{transform:none!important}"),
    "no flying clip": css("#overview.flying .inside{clip-path:none!important}"),
    "pieces do not fly": `Element.prototype.animate = () => ({ finished: Promise.resolve(), cancel() {} });`,
    "nothing moves": css("*,*::before,*::after{transition:none!important;animation:none!important}") + `Element.prototype.animate = () => ({ finished: Promise.resolve(), cancel() {} });`,
  };
  for (const [name, js] of Object.entries(V)) {
    $("adb", "logcat", "-c");
    let b, at = "start", n = 0;
    try {
      b = await launch("android", { port: site.port });
      const t = await b.look("light");
      if (name === "as it is") console.log(b.version());
      await t.go(site.base); await t.until(`!$("find").hidden`);
      await t.run(js);
      for (; n < 6; n++) {
        at = "open"; await t.click(".name"); await t.until(`$("overview").matches(":popover-open")`); at = "opened"; await wait(500); await t.js("1");
        at = "place"; await t.js(`(r => document.elementFromPoint(r.x + 50, r.y + 50).tagName)($("overview").getBoundingClientRect())`);
        at = "picture"; await t.png(path.join(out, name.replace(/\W+/g, "-") + ".png"));
        at = "close"; await t.click(".name"); await t.until(`!$("overview").matches(":popover-open")`); at = "closed"; await wait(500); await t.js("1");
      }
      console.log("FINE   ", name);
    } catch (e) { console.log("CRASHED", name, "| round", n, "|", at, "|", e.message.slice(0, 120)); }
    await wait(1500);
    const log = $("adb", "logcat", "-d", "-v", "time", "-b", "main,system,crash");
    fs.writeFileSync(path.join(out, name.replace(/\W+/g, "-") + ".log"), log);
    console.log(log.split("\n").filter(l => /F\/|FATAL|signal \d|Abort message|lowmemory|Killing.*chrome|has died|chromium.*(ERROR|FATAL|Check)/i.test(l)).slice(0, 14).map(l => "      " + l.slice(0, 260)).join("\n"));
    await Promise.race([b?.stop().catch(() => {}), wait(15_000)]);
    $("adb", "shell", "am", "force-stop", "com.android.chrome");
  }
}
if (which === "safari") {
  const shot = n => console.log(n, $("screencapture", "-x", path.join(out, n + ".png")) || "taken");
  const b = await launch("safari", { port: site.port }), t = await b.look("light");
  await t.go("data:text/html,<body style='background:gold'><h1>Only a heading</h1>"); await wait(1500);
  await t.png(path.join(out, "driver-plain.png")); shot("screen-plain");
  await t.go(site.base); await wait(3000);
  await t.png(path.join(out, "driver-page.png")); shot("screen-page");
  console.log(await t.js(`JSON.stringify({ hidden: document.hidden, state: document.visibilityState, focus: document.hasFocus(), size: [innerWidth, innerHeight], scale: devicePixelRatio, transparency: matchMedia("(prefers-reduced-transparency)").media })`));
  const id = await t.find("h1");
  fs.writeFileSync(path.join(out, "driver-h1.png"), Buffer.from(await t.ask("GET", `/element/${id}/screenshot`), "base64"));
  await t.click(".name"); await wait(1000); await t.png(path.join(out, "driver-sheet.png")); shot("screen-sheet");
  await t.key("Escape"); await wait(500); console.log("focus after Escape:", await t.js("document.activeElement.className"));
  // Where the first command is wider than its box
  await t.go(site.base + "not-there/");
  await t.run(`document.body.className = ""; document.body.innerHTML = '<iframe id="frame" style="border:0;display:block;width:912px;height:1368px" src="${site.base}"></iframe>'`);
  await wait(3000);
  for (const w of [860, 900, 912, 928, 1100, 1280]) console.log(w, await t.js(`(() => { $("frame").style.width = "${w}px"; const d = $("frame").contentDocument, c = d.querySelector(".cmd code"), r = d.createRange(); r.selectNodeContents(c); return JSON.stringify({ client: c.clientWidth, scroll: c.scrollWidth, box: c.getBoundingClientRect().toJSON(), lines: [...r.getClientRects()].map(x => [x.left, x.right, x.top]) }); })()`));
  for (const [name, on] of [["dark", ["osascript", "-e", 'tell application "System Events" to tell appearance preferences to set dark mode to true']], ["contrast", ["defaults", "write", "com.apple.universalaccess", "increaseContrast", "-bool", "true"]], ["transparency", ["defaults", "write", "com.apple.universalaccess", "reduceTransparency", "-bool", "true"]]]) {
    console.log(name, $(...on));
    await b.stop().catch(() => {}); $("killall", "Safari"); await wait(1500);
    BROWSERS.safari.look = () => {}; const b2 = await launch("safari", { port: site.port }), t2 = await b2.look("calm");
    await t2.go(site.base); await wait(1500);
    console.log(name, await t2.js(`JSON.stringify(["(prefers-color-scheme: dark)", "(prefers-contrast: more)", "(prefers-reduced-transparency: reduce)", "(prefers-reduced-motion: reduce)", "(forced-colors: active)"].map(q => [q, matchMedia(q).media, matchMedia(q).matches]))`));
    shot("screen-" + name); await b2.stop().catch(() => {});
  }
}
if (which === "windows") {
  const ps = (s) => $("powershell", "-NoProfile", "-Command", s);
  console.log(ps("Get-Process | Where-Object { $_.MainWindowTitle } | ForEach-Object { $_.ProcessName + ' | ' + $_.MainWindowTitle }"));
}
process.exit(0);
