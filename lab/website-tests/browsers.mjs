// Starts the browsers and tells them how to look. A look is a wish: the tests ask the page whether the browser has followed it.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { bridge } from "./bridge.mjs";
import { front, picture } from "./desktop.mjs";
import { pixels } from "./png.mjs";
import { call, Session, wait } from "./webdriver.mjs";

const run = (program, ...all) => execFileSync(program, all, { encoding: "utf8", timeout: 180_000, stdio: ["ignore", "pipe", "pipe"] });
// The browser may play sound without a click only where a test starts it, and never aloud
const CHROMIUM = ["--mute-audio", "--no-first-run", "--no-default-browser-check", "--disable-search-engine-choice-screen"];
const WANTED = {
  light: {},
  dark: { "prefers-color-scheme": "dark" },
  calm: { "prefers-reduced-motion": "reduce" },
  solid: { "prefers-reduced-transparency": "reduce" },
  contrast: { "prefers-contrast": "more" },
  forced: { "forced-colors": "active" },
};
// The media query that is true if the browser has followed a wish
export const proof = look => Object.entries(WANTED[look]).map(([name, value]) => `(${name}: ${value})`)[0] || "all";

// If neither a wish nor its opposite is true, the browser has never heard of it
export const known = look => Object.keys(WANTED[look]).map(name => `["${name}: ${name === "forced-colors" ? "none" : name === "prefers-color-scheme" ? "light" : "no-preference"}", "${name}: ${WANTED[look][name]}"].some(q => matchMedia("(" + q + ")").matches)`)[0];

// follows: the looks that a browser is known to follow. If it does not, that is a fault and not "not tested".
const ALL = Object.keys(WANTED);

// GitHub's machines say in the environment where the drivers are; elsewhere they must be on the PATH
const driver = (variable, name) => process.env[variable] ? path.join(process.env[variable], name + (process.platform === "win32" ? ".exe" : "")) : name;
const emulated = vendor => (t, look) => t.ask("POST", `/${vendor}/cdp/execute`, {
  cmd: "Emulation.setEmulatedMedia",
  params: { features: Object.values(WANTED).flatMap(Object.keys).map(name => ({ name, value: WANTED[look][name] ?? (name === "prefers-color-scheme" ? "light" : "") })) },
});

const FIREFOX = {
  dark: { "ui.systemUsesDarkTheme": 1 },
  calm: { "ui.prefersReducedMotion": 1 },
  solid: { "ui.prefersReducedTransparency": 1, "layout.css.prefers-reduced-transparency.enabled": true },   // Firefox has it, but turned off
  contrast: { "ui.useAccessibilityTheme": 1, "browser.display.document_color_use": 1 },
  forced: { "browser.display.document_color_use": 2 },
};
// The pictures that Firefox gives to a driver leave out the blur of the glass. So on machines that are thrown away it gets a real
// window, and the picture is cut out of that of the whole screen. On Linux there is no screen.
const SCREEN = !!process.env.CI && process.platform !== "linux";
async function seen(t) {
  if (process.platform === "win32") front("firefox", "");
  const [x, y, w, h, scale] = await t.js("[mozInnerScreenX, mozInnerScreenY, innerWidth, innerHeight, devicePixelRatio]");
  const name = path.join(os.tmpdir(), "website-screen.png");
  await wait(150);
  picture(name);
  const all = pixels(fs.readFileSync(name)), box = [x, y, w, h].map(v => Math.round(v * scale));
  if (box[0] < 0 || box[1] < 0 || box[0] + box[2] > all.width || box[1] + box[3] > all.height) return null;   // larger than the screen
  return all.cut(...box);
}
const simctl = (...all) => run("xcrun", "simctl", ...all);
// Starts the plainest device of the newest iOS that is installed
function boot(kind) {
  // The keyboard on the glass comes only if the simulator does not use that of the computer
  if (process.env.CI) run("defaults", "write", "com.apple.iphonesimulator", "ConnectHardwareKeyboard", "-bool", "false");
  const { devices } = JSON.parse(simctl("list", "devices", "available", "--json")), number = runtime => Number(/iOS-(\d+)-(\d+)/.exec(runtime)?.slice(1).map(n => n.padStart(3, "0")).join(""));
  const newest = Object.keys(devices).filter(r => number(r) && devices[r].some(d => d.name.startsWith(kind))).sort((a, b) => number(b) - number(a))[0];
  if (!newest) throw new Error(`no ${kind} is installed in the simulator`);
  const { udid } = devices[newest].filter(d => d.name.startsWith(kind)).sort((a, b) => a.name.length - b.name.length)[0];
  execFileSync("xcrun", ["simctl", "bootstatus", udid, "-b"], { stdio: "ignore", timeout: 420_000 });
  return udid;
}
const simulator = kind => ({
  name: `Safari on ${kind} (iOS Simulator)`, phone: true, program: () => "/usr/bin/safaridriver", arguments: port => ["--port", port], fresh: true, follows: ["dark", "contrast"], slow: true,
  async prepare(options) {
    options.udid ||= boot(kind);
    // A new phone is busy with itself for some minutes. Until then a tap can take so long that it becomes a long press.
    for (const end = Date.now() + 5 * 60_000; process.env.CI && os.loadavg()[0] > os.cpus().length * 1.5 && Date.now() < end;) await wait(5000);
    console.log(`${kind}: load ${os.loadavg()[0].toFixed(1)} on ${os.cpus().length} processors`);
  },
  capabilities: (_, { udid }) => ({ browserName: "Safari", platformName: "iOS", "safari:useSimulator": true, "safari:deviceUDID": udid }),
  look(look, { udid }) {
    simctl("ui", udid, "appearance", look === "dark" ? "dark" : "light");
    simctl("ui", udid, "increase_contrast", look === "contrast" ? "enabled" : "disabled");
    const set = (name, on) => simctl("spawn", udid, "defaults", "write", "com.apple.Accessibility", name, "-bool", String(on));
    set("ReduceMotionEnabled", look === "calm");
    set("EnhancedBackgroundContrastEnabled", look === "solid");
  },
  clipboard: ({ udid }) => simctl("pbpaste", udid),
  screen: ({ udid }, file) => simctl("io", udid, "screenshot", file),
});

export const BROWSERS = {
  firefox: {
    name: "Firefox", program: () => driver("GECKOWEBDRIVER", "geckodriver"), arguments: port => ["--port", port], fresh: true, paste: true, follows: ["dark", "calm"], ...(SCREEN ? { window: [1000, 720], seen } : { flat: true }),
    // Windows would lay its messages over the page
    prepare() { if (SCREEN && process.platform === "win32") run("reg", "add", "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\PushNotifications", "/v", "ToastEnabled", "/t", "REG_DWORD", "/d", "0", "/f"); },
    capabilities: (look, { show }) => ({
      browserName: "firefox",
      "moz:firefoxOptions": { args: show || SCREEN ? [] : ["-headless"], prefs: { "ui.systemUsesDarkTheme": 0, "ui.prefersReducedMotion": 0, ...FIREFOX[look] } },
    }),
    look() {},
  },
  chrome: {
    name: "Chrome", program: () => driver("CHROMEWEBDRIVER", "chromedriver"), arguments: port => ["--port=" + port], paste: true, follows: ALL, window: [1280, 800],
    capabilities: (_, { show }) => ({ browserName: "chrome", "goog:chromeOptions": { args: [...CHROMIUM, ...(show ? [] : ["--headless=new"])] } }),
    look: emulated("goog"),
  },
  edge: {
    name: "Edge", program: () => driver("EDGEWEBDRIVER", "msedgedriver"), arguments: port => ["--port=" + port], paste: true, follows: ALL, window: [1280, 800],
    capabilities: (_, { show }) => ({ browserName: "MicrosoftEdge", "ms:edgeOptions": { args: [...CHROMIUM, ...(show ? [] : ["--headless=new"])] } }),
    look: emulated("ms"),
  },
  safari: {
    name: "Safari", program: () => "/usr/bin/safaridriver", arguments: port => ["--port", port], fresh: true, tab: ["Alt", "Tab"], window: [1280, 800], follows: ["dark", "calm", "contrast"],
    capabilities: () => ({ browserName: "safari" }),
    look(look) {                       // changes the whole computer, so only on a machine that is thrown away
      if (!process.env.CI) return;
      try { run("killall", "Safari"); } catch { /* it was not running */ }
      const set = (...all) => { try { run("defaults", ...all); } catch { /* the page will say that nothing has changed */ } };
      // The setting of the whole Mac, as in System Settings
      try { run("osascript", "-e", `tell application "System Events" to tell appearance preferences to set dark mode to ${look === "dark"}`); } catch (e) { console.error("dark: " + e.message.split("\n")[0]); }
      set("write", "com.apple.universalaccess", "increaseContrast", "-bool", String(look === "contrast"));
      set("write", "com.apple.universalaccess", "reduceMotion", "-bool", String(look === "calm"));
      set("write", "com.apple.universalaccess", "reduceTransparency", "-bool", String(look === "solid"));
      // On GitHub's Macs, which have no real graphics card, Safari leaves the content of every page blank, also of a page with
      // nothing but a heading. It draws them if the processor does the drawing.
      for (const name of ["UseGPUProcessForDOMRenderingEnabled", "AcceleratedDrawingEnabled", "UseCGDisplayListsForDOMRendering"])
        for (const key of ["WebKitPreferences." + name[0].toLowerCase() + name.slice(1), "WebKitExperimental" + name, "WebKitInternal" + name]) set("write", "com.apple.Safari", key, "-bool", "false");
    },
    clipboard: () => run("pbpaste"),
  },
  iphone: simulator("iPhone"),
  ipad: simulator("iPad"),
  android: {
    name: "Chrome on Android (emulator)", phone: true, program: () => process.env.ANDROID_CHROMEDRIVER || "chromedriver", arguments: port => ["--port=" + port], follows: ALL,
    capabilities: () => ({ browserName: "chrome", "goog:chromeOptions": { androidPackage: "com.android.chrome", args: CHROMIUM } }),
    // An old Chrome may show the list of its tabs instead of the page, which then stands still
    async ready(t) { for (let i = 0; i < 4 && !await t.js(`document.visibilityState === "visible"`); i++) { run("adb", "shell", "input", "keyevent", "KEYCODE_BACK"); await wait(2000); } },
    reach: port => run("adb", "reverse", `tcp:${port}`, `tcp:${port}`),   // localhost of the phone is this computer
    look: emulated("goog"),
    screen: (_, file) => fs.writeFileSync(file, execFileSync("adb", ["exec-out", "screencap", "-p"], { timeout: 60_000, maxBuffer: 1e8 })),
  },
  // Without a driver, for a computer that has only the browser. Close to the real thing, but not a proof of it.
  "chrome-bridge": { name: "Chrome (by our own bridge)", bridge: "chrome", follows: ALL, capabilities: () => ({}), look: emulated("goog") },
  "phone-bridge": { name: "Chrome in the size of a phone (by our own bridge)", bridge: "chrome", phone: true, follows: ALL, capabilities: () => ({}), look: emulated("goog") },
  "edge-bridge": { name: "Edge (by our own bridge)", bridge: "edge", follows: ALL, capabilities: () => ({}), look: emulated("goog") },
};

const freePort = () => new Promise((done, fail) => {
  const s = net.createServer().once("error", fail).listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => done(port)); });
});

// Gives { kind, look(name), stop() }. look() starts the browser, or changes how it looks, and gives its session.
export async function launch(which, options = {}) {
  const kind = BROWSERS[which];
  if (!kind) throw new Error(`no browser "${which}". There are: ${Object.keys(BROWSERS).join(", ")}`);
  await kind.prepare?.(options);
  let base, stopDriver;
  if (kind.bridge) ({ base, stop: stopDriver } = await bridge(kind.bridge, { ...options, phone: kind.phone }));
  else {
    const port = await freePort(), log = options.log ? fs.openSync(options.log, "a") : "ignore";
    const child = spawn(kind.program(), kind.arguments(String(port)), { stdio: ["ignore", log, log], windowsHide: true });
    let broken;
    child.once("error", e => { broken = e; }).once("exit", code => { broken ??= new Error(`the driver has ended with ${code}`); });
    base = `http://localhost:${port}`;
    stopDriver = async () => { child.kill(); };
    for (const end = Date.now() + 180_000; ;) {
      if (broken) throw broken;
      try { if ((await call(base + "/status", "GET", null, 5000)).ready !== false) break; } catch (e) { if (Date.now() > end) { child.kill(); throw e; } }
      await wait(100);
    }
  }
  kind.reach?.(options.port);
  let t, now;
  const close = async () => { const old = t; t = undefined; if (old) await old.end(); };
  return {
    kind, version: () => [t.got.browserName, t.got.browserVersion, t.got.platformName, t.got["safari:platformVersion"], os.release()].filter(Boolean).join(" "),
    screen: file => kind.screen(options, file),
    async again() { const old = t; t = undefined; await old?.end().catch(() => {}); },
    clipboard: kind.clipboard && (() => kind.clipboard(options)),
    async look(look) {
      if (t && look === now) return t;
      if (kind.fresh || !t) {          // these browsers read their settings when they start
        await close();
        if (kind.fresh) await kind.look(look, options);
        t = await Session.start(base, kind.capabilities(look, options));
        Object.assign(t, { phone: !!kind.phone, slow: !!kind.slow, tab: kind.tab || ["Tab"] });
        if (kind.window) await t.size(...kind.window);
        if (kind.seen) t.seen = kind.seen;
        await kind.ready?.(t);
      }
      if (!kind.fresh) await kind.look(t, look);
      now = look;
      return t;
    },
    async stop() { try { await close(); if (kind.fresh) await kind.look("light", options); } finally { await stopDriver(); } },
  };
}
