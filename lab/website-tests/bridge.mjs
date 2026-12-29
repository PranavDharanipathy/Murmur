/* A small WebDriver server in front of the DevTools of Chrome or Edge, for a computer without their drivers. It knows only what
   webdriver.mjs asks for. The browser stays unseen and unheard, reaches only this computer, and never gets the real clipboard. */
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { wait } from "./webdriver.mjs";

const PLACES = {
  chrome: ["C:/Program Files/Google/Chrome/Application/chrome.exe", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome"],
  edge: ["C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe", "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge", "/usr/bin/microsoft-edge"],
};
const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";
// WebDriver's sign for a key: [key, code, number in Windows, modifier in DevTools]
const KEYS = {
  "\uE003": ["Backspace", "Backspace", 8], "\uE004": ["Tab", "Tab", 9], "\uE007": ["Enter", "Enter", 13], "\uE008": ["Shift", "ShiftLeft", 16, 8],
  "\uE009": ["Control", "ControlLeft", 17, 2], "\uE00A": ["Alt", "AltLeft", 18, 1], "\uE00C": ["Escape", "Escape", 27], "\uE013": ["ArrowUp", "ArrowUp", 38],
  "\uE015": ["ArrowDown", "ArrowDown", 40], "\uE03D": ["Meta", "MetaLeft", 91, 4], " ": [" ", "Space", 32], "/": ["/", "Slash", 191],
};
const NO_CLIPBOARD = `Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async () => { throw new Error("no clipboard here"); } } });`;
const problem = (error, message) => Object.assign(new Error(message), { error });

export async function bridge(which, { address, phone } = {}) {
  const program = PLACES[which].find(p => fs.existsSync(p));
  if (!program) throw new Error("cannot find " + which);
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "website-test-"));
  const child = spawn(program, [
    "--headless=new", "--mute-audio", "--no-first-run", "--no-default-browser-check", "--disable-background-networking", "--disable-component-update",
    "--disable-sync", "--disable-extensions", "--disable-breakpad", ...(address ? [] : ["--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE localhost , EXCLUDE 127.0.0.1"]),
    "--remote-debugging-port=0", "--user-data-dir=" + profile, "about:blank",
  ], { stdio: "ignore", windowsHide: true });
  let port;
  for (const end = Date.now() + 30_000; !port;) {
    try { port = fs.readFileSync(path.join(profile, "DevToolsActivePort"), "utf8").split("\n")[0]; } catch {
      if (Date.now() > end) { child.kill(); throw new Error(which + " does not start"); }
      await wait(50);
    }
  }
  const about = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
  const socket = new WebSocket(about.webSocketDebuggerUrl);
  await new Promise((done, fail) => { socket.onopen = done; socket.onerror = fail; });
  const open = new Map(), heard = new Set();
  let number = 0, target, tab, down = 0;
  socket.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (!m.id) return heard.forEach(h => h(m));
    const { done, fail } = open.get(m.id);
    open.delete(m.id);
    if (m.error) fail(problem("unknown error", m.error.message)); else done(m.result);
  };
  const send = (method, params = {}, sessionId = tab) => new Promise((done, fail) => {
    open.set(++number, { done, fail });
    socket.send(JSON.stringify({ id: number, method, params, sessionId }));
  });
  const evaluate = async (body, args, byValue = true) => {
    const { result } = await send("Runtime.evaluate", { expression: "globalThis" });
    const r = await send("Runtime.callFunctionOn", { objectId: result.objectId, functionDeclaration: `function () { ${body} }`, arguments: args, returnByValue: byValue, awaitPromise: true, userGesture: true });
    if (r.exceptionDetails) throw problem("javascript error", r.exceptionDetails.exception?.description || r.exceptionDetails.text);
    return r.result;
  };
  const on = async (id, body, ...values) => {
    const r = await send("Runtime.callFunctionOn", { objectId: id, functionDeclaration: `function (...given) { ${body} }`, arguments: values.map(value => ({ value })), returnByValue: true });
    if (r.exceptionDetails) throw problem("stale element reference", r.exceptionDetails.exception?.description);
    return r.result.value;
  };
  const spoken = async (id, what) => (await send("Accessibility.getPartialAXTree", { objectId: id, fetchRelatives: false })).nodes[0]?.[what]?.value ?? "";
  const mouse = (type, x, y) => phone ? type === "mouseMoved" || send("Input.dispatchTouchEvent", type === "mousePressed" ? { type: "touchStart", touchPoints: [{ x, y }] } : { type: "touchEnd", touchPoints: [] }) : send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  async function key(value, up) {
    const [name, code, vk, modifier] = KEYS[value] || [value, /[a-z]/i.test(value) ? "Key" + value.toUpperCase() : "", value.toUpperCase().charCodeAt(0)];
    if (modifier) down = up ? down & ~modifier : down | modifier;
    const text = up || down & 7 ? undefined : name === "Enter" ? "\r" : name.length === 1 ? name : undefined;
    await send("Input.dispatchKeyEvent", { type: up ? "keyUp" : text ? "keyDown" : "rawKeyDown", key: name, code, windowsVirtualKeyCode: vk, modifiers: down, text });
  }
  const loads = start => new Promise((done, fail) => {
    const late = setTimeout(() => { heard.delete(hear); fail(problem("timeout", "the page does not load")); }, 30_000);
    const hear = m => { if (m.sessionId === tab && m.method === "Page.loadEventFired") { clearTimeout(late); heard.delete(hear); done(null); } };
    heard.add(hear);
    start().catch(e => { clearTimeout(late); heard.delete(hear); fail(e); });
  });

  const answers = {
    "GET /status": () => ({ ready: true }),
    async "POST /session"() {
      const { browserContextId } = await send("Target.createBrowserContext", {}, undefined);
      ({ targetId: target } = await send("Target.createTarget", { url: "about:blank", browserContextId }, undefined));
      ({ sessionId: tab } = await send("Target.attachToTarget", { targetId: target, flatten: true }, undefined));
      for (const part of ["Page", "Runtime"]) await send(part + ".enable");
      await send("Emulation.setFocusEmulationEnabled", { enabled: true });
      await send("Emulation.setDeviceMetricsOverride", phone ? { width: 390, height: 844, deviceScaleFactor: 3, mobile: true } : { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
      if (phone) await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await send("Page.addScriptToEvaluateOnNewDocument", { source: NO_CLIPBOARD });
      const [browserName, browserVersion] = about.Browser.split("/");
      return { sessionId: "one", capabilities: { browserName: which === "edge" ? "Edge" : browserName, browserVersion } };
    },
    async "DELETE "() { await send("Target.closeTarget", { targetId: target }, undefined); return null; },
    "POST /timeouts": () => null,
    "POST /url": ({ url }) => loads(async () => { const { errorText } = await send("Page.navigate", { url }); if (errorText) throw problem("unknown error", errorText); }),
    async "POST /back"() { await evaluate("history.back()"); return null; },
    "POST /execute/sync": async ({ script }) => (await evaluate(script)).value ?? null,
    async "POST /element"({ value }) {
      const { objectId } = await evaluate(`return document.querySelector(${JSON.stringify(value)})`, [], false);
      if (!objectId) throw problem("no such element", "no element " + value);
      return { [ELEMENT]: objectId };
    },
    async "POST /element/ID/click"(_, id) {
      const [x, y, free] = await on(id, `
        const first = () => this.getClientRects()[0], inside = r => r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth;
        if (!first()) return [];
        if (!inside(first())) this.scrollIntoView({ block: "end", inline: "nearest", behavior: "instant" });
        const r = first(), x = (Math.max(0, r.left) + Math.min(innerWidth, r.right)) / 2, y = (Math.max(0, r.top) + Math.min(innerHeight, r.bottom)) / 2;
        const top = document.elementFromPoint(x, y);
        return [x, y, !!top && (this.contains(top) || this === top)];`);
      if (x === undefined) throw problem("element not interactable", "it has no place on the page");
      if (!free) throw problem("element click intercepted", "something else lies on top");
      await mouse("mouseMoved", x, y);
      await mouse("mousePressed", x, y);
      await mouse("mouseReleased", x, y);
      return null;
    },
    "GET /element/ID/computedrole": (_, id) => spoken(id, "role"),
    "GET /element/ID/computedlabel": (_, id) => spoken(id, "name"),
    async "POST /element/ID/value"({ text }, id) {
      await on(id, "if (document.activeElement !== this) this.focus();");
      for (const c of text) { await key(c); await key(c, true); }
      return null;
    },
    async "POST /actions"({ actions }) {
      let at = [0, 0];
      for (const { type, actions: steps } of actions) for (const s of steps) {
        if (type === "key") await key(s.value, s.type === "keyUp");
        else if (s.type === "pointerMove") await mouse("mouseMoved", ...at = [s.x, s.y]);
        else await mouse(s.type === "pointerDown" ? "mousePressed" : "mouseReleased", ...at);
      }
      return null;
    },
    async "POST /window/rect"({ width, height }) { await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false }); return null; },
    "GET /screenshot": async () => (await send("Page.captureScreenshot", { format: "png" })).data,
    "POST /print": async () => (await send("Page.printToPDF", { printBackground: true })).data,
    "POST /goog/cdp/execute": ({ cmd, params }) => send(cmd, params),
  };
  const server = http.createServer(async (ask, answer) => {
    let status = 200, value;
    try {
      let body = "";
      for await (const part of ask) body += part;
      const [, where, id, rest] = /^(?:\/session\/one)?(?:(\/element)\/([^/]+)(\/.*)|.*)$/.exec(ask.url);
      const name = `${ask.method} ${id ? where + "/ID" + rest : ask.url.replace(/^\/session\/one/, "")}`;
      if (!answers[name]) throw problem("unknown command", name);
      value = await answers[name](body ? JSON.parse(body) : {}, id && decodeURIComponent(id));
    } catch (e) {
      status = 500;
      value = { error: e.error || "unknown error", message: e.message, stacktrace: "" };
    }
    answer.writeHead(status, { "content-type": "application/json; charset=utf-8" }).end(JSON.stringify({ value }));
  });
  await new Promise(done => server.listen(0, "127.0.0.1", done));
  return {
    base: `http://127.0.0.1:${server.address().port}`,
    async stop() {
      server.close();
      server.closeAllConnections();
      const gone = new Promise(done => child.once("exit", done));
      await Promise.race([send("Browser.close", {}, undefined).catch(() => {}), wait(3000)]);
      await Promise.race([gone, wait(5000)]);
      child.kill();
      for (let i = 0; i < 100; i++) try { fs.rmSync(profile, { recursive: true, force: true }); return; } catch { await wait(200); }
      console.error("could not delete " + path.basename(profile));
    },
  };
}
