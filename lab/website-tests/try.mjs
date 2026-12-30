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
    "overlay only": css("#overview{transition:overlay 200ms allow-discrete!important}"),
    "display only": css("#overview{transition:display 200ms allow-discrete!important}"),
    "as it is": "",
    "both, not fixed": css("#overview{position:absolute!important}"),
    "both, no overflow": css("#overview .inside{overflow:visible!important;clip-path:none!important}"),
    "both, search": css("#overview{transition:display 200ms allow-discrete, overlay 200ms allow-discrete!important}#overview .glass,#overview .words{transition:none!important}"),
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
  const { pixels } = await import("./png.mjs");
  const shown = png => { const p = pixels(png), s = new Set(); for (let x = 5; x < p.width - 30; x += 5) for (let y = 40; y < p.height - 5; y += 5) s.add(p.at(x, y).join()); return s.size + " colours, " + p.width + " x " + p.height; };
  BROWSERS.safari.look = () => {};
  const names = ["UseGPUProcessForDOMRenderingEnabled", "UseGPUProcessForDisplayCapture", "AcceleratedDrawingEnabled", "UseCGDisplayListsForDOMRendering", "RemoteLayerTreeEnabled"];
  const sets = {
    "as it is": [],
    "no GPU process": names.slice(0, 1), "no display lists": [names[3]], "no accelerated drawing": [names[2]], "none of them": names,
  };
  for (const [name, off] of Object.entries(sets)) {
    $("killall", "Safari"); await wait(1000);
    for (const n of off) for (const k of ["WebKitPreferences." + n[0].toLowerCase() + n.slice(1), "WebKitPreferences." + n, "WebKitExperimental" + n, "WebKitInternal" + n, "WebKitDebug" + n, "WebKit" + n]) for (const d of ["com.apple.Safari", "com.apple.WebDriver", "com.apple.WebKit.WebContent"]) $("defaults", "write", d, k, "-bool", "false");
    const b = await launch("safari", { port: site.port }), t = await b.look("light");
    await t.go(site.base); await wait(2500);
    const f = n => path.join(out, name.replaceAll(" ", "-") + "-" + n + ".png");
    console.log(name, "|", b.version(), "|", shown(await t.png(f("driver"))));
    if (name === "as it is") {
      for (const css of ["html", "body", ".top"]) { const id = await t.find(css), png = Buffer.from(await t.ask("GET", "/element/" + id + "/screenshot"), "base64"); fs.writeFileSync(f(css.replace(".", "")), png); console.log(css, shown(png)); }
      await t.run('one("#speed").scrollIntoView()'); await t.click(".name"); await wait(1000);
      for (const css of ["html", "#overview"]) { const id = await t.find(css), png = Buffer.from(await t.ask("GET", "/element/" + id + "/screenshot"), "base64"); fs.writeFileSync(f("sheet-" + css.replace("#", "")), png); console.log(css, shown(png)); }
      await t.go(site.base + "not-there/");
      await t.run("document.body.className = ''; document.body.innerHTML = '<iframe id=frame style=\"border:0;display:block;width:912px;height:1368px\" src=\"" + site.base + "\"></iframe>'");
      await wait(3000);
      const bad = [];
      for (let w = 1300; w > 320; w -= 1) { const x = await t.run("$('frame').style.width = '" + w + "px'; const c = $('frame').contentDocument.querySelector('.cmd code'); return c.scrollWidth - c.clientWidth;"); if (x > 1) bad.push([w, x]); }
      console.log("cut off at", JSON.stringify(bad));
    }
    await b.stop().catch(() => {});
  }
}
if (which === "windows") {
  const ps = (s) => $("powershell", "-NoProfile", "-Command", s);
  console.log(ps("Get-Process | Where-Object { $_.MainWindowTitle } | ForEach-Object { $_.ProcessName + ' | ' + $_.MainWindowTitle }"));
}
process.exit(0);
