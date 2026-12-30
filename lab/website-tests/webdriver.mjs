// The W3C WebDriver protocol over fetch: what the tests need of it, in the same way for every browser.
import fs from "node:fs";
import path from "node:path";

const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";
const KEYS = {
  Backspace: "\uE003", Tab: "\uE004", Enter: "\uE007", Shift: "\uE008", Control: "\uE009", Alt: "\uE00A", Escape: "\uE00C", " ": " ",
  ArrowUp: "\uE013", ArrowDown: "\uE015", Meta: "\uE03D",
};
// Every script gets these three. The page's own variables cannot be seen from here in all browsers.
const SHORT = "const $ = id => document.getElementById(id), one = s => document.querySelector(s), all = s => [...document.querySelectorAll(s)];\n";

const TAP = `window.__heard = window.__script = false; window.__tap = "wait";
  if (!window.__taps) {
    window.__taps = true;
    const eat = e => { e.stopImmediatePropagation(); if (e.cancelable) e.preventDefault(); }, on = (kind, run) => addEventListener(kind, run, { capture: true, passive: false });
    on("pointerdown", e => { if (__tap === "done") eat(e); });
    on("touchstart", e => { if (__tap === "done") eat(e); else __tap = "down"; });
    on("pointerup", e => { if (__tap !== "down") eat(e); });
    on("touchend", e => { if (__tap === "down") __tap = "done"; else eat(e); });
    on("click", e => { if (__script && e.isTrusted) eat(e); else window.__heard = true; });
  }`;

export const wait = ms => new Promise(done => setTimeout(done, ms));

export async function call(url, method = "GET", body, limit = 60_000) {
  const answer = await fetch(url, {
    method, signal: AbortSignal.timeout(limit), headers: { "content-type": "application/json" }, body: method === "POST" ? JSON.stringify(body ?? {}) : undefined,
  });
  const text = await answer.text();
  let value;
  try { value = JSON.parse(text).value; } catch { throw Object.assign(new Error(`the driver answered ${answer.status}: ${text.slice(0, 200)}`), { code: answer.status === 404 ? "unknown command" : "" }); }
  if (!answer.ok) throw Object.assign(new Error(`${value?.error}: ${(value?.message || "").split("\n")[0]}`), { code: value?.error });
  return value;
}

export class Session {
  static async start(driver, capabilities) {
    const { sessionId, capabilities: got } = await call(driver + "/session", "POST", { capabilities: { alwaysMatch: capabilities } }, 240_000);
    const t = new Session();
    Object.assign(t, { driver, id: sessionId, got });
    await t.ask("POST", "/timeouts", { script: 30_000, pageLoad: 60_000, implicit: 0 });
    return t;
  }
  ask(method, where, body) { return call(`${this.driver}/session/${this.id}${where}`, method, body); }
  end() { return this.ask("DELETE", ""); }

  go(url) { return this.ask("POST", "/url", { url }); }
  back() { return this.ask("POST", "/back"); }
  // The value of an expression in the page
  js(expression) { return this.ask("POST", "/execute/sync", { script: SHORT + `return (${expression});`, args: [] }); }
  // Statements, with an optional return
  run(statements) { return this.ask("POST", "/execute/sync", { script: SHORT + statements, args: [] }); }
  async until(expression, limit = 10_000) {
    const end = Date.now() + limit;
    let last = "";
    do {
      // While another page is on its way, a script may fail: that is not yet the answer
      try { const value = await this.js(expression); if (value) return value; last = ""; } catch (e) { last = `, and at the end: ${e.message}`; }
      await wait(50);
    } while (Date.now() < end);
    throw new Error(`waited ${limit / 1000} s in vain for ${expression}${last}`);
  }

  async find(css) { return (await this.ask("POST", "/element", { using: "css selector", value: css }))[ELEMENT]; }
  // A real click or tap: the browser scrolls there, and refuses if something else lies on top
  async click(css) { return this.late ? this.tap(css) : this.ask("POST", `/element/${await this.find(css)}/click`); }
  /* The simulator of iOS 26 gives a page every touch too late: the finger that goes up arrives only together with the next touch.
     A tap alone therefore becomes a long press. So a second tap follows at once. It pushes the first one through, and the page
     never hears of it: TAP takes it away before all others. */
  async tap(css) {
    await this.find(css);
    for (let i = 0; i < 3; i++) {
      const [x, y, free] = await this.js(`((e, first, inside) => {
        if (!first()) return [];
        if (!inside(first())) e.scrollIntoView({ block: "center", inline: "nearest", behavior: "instant" });
        const r = first(), x = (Math.max(0, r.left) + Math.min(innerWidth, r.right)) / 2, y = (Math.max(0, r.top) + Math.min(innerHeight, r.bottom)) / 2, top = document.elementFromPoint(x, y);
        return [Math.round(x), Math.round(y), !!top && (e.contains(top) || !!top.closest("label")?.contains(e))];
      })(one(${JSON.stringify(css)}), () => one(${JSON.stringify(css)}).getClientRects()[0], r => r.top >= 0 && r.bottom <= innerHeight)`);
      if (x === undefined) throw new Error(css + " has no place on the page");
      if (!free) throw new Error("something else lies on top of " + css);
      await this.run(TAP);
      const touch = () => this.press(x, y);
      await touch();
      await touch().catch(e => { if (!/no such|stale/.test(e.code)) throw e; });
      for (let n = 0; n < 15; n++) { if (await this.js("window.__heard !== false").catch(() => true)) return; await wait(100); }
    }
    (this.scripted ??= []).push(css);     // the test says so: this was no finger
    // From now on a finger that comes late after all is taken away, so that nothing is pressed twice
    await this.run(`window.__tap = "done"; window.__script = true; one(${JSON.stringify(css)}).click()`);
  }
  async type(css, text) {
    const old = this.late && await this.js(`one(${JSON.stringify(css)}).value`);
    await this.ask("POST", `/element/${await this.find(css)}/value`, { text });
    if (!this.late) return;
    for (let n = 0; n < 20; n++) { if (await this.js(`one(${JSON.stringify(css)}).value`) !== old) return; await wait(100); }
    (this.scripted ??= []).push("the keys");
    await this.run(`const e = one(${JSON.stringify(css)}); e.value += ${JSON.stringify(text)}; e.dispatchEvent(new Event("input", { bubbles: true }));`);
  }
  // The role and the name that the browser tells a screen reader
  async spoken(css) {
    const id = await this.find(css);
    return [await this.ask("GET", `/element/${id}/computedrole`), await this.ask("GET", `/element/${id}/computedlabel`)];
  }
  async key(...names) {
    const values = names.map(n => KEYS[n] ?? n);
    const actions = [...values.map(value => ({ type: "keyDown", value })), ...values.reverse().map(value => ({ type: "keyUp", value }))];
    await this.ask("POST", "/actions", { actions: [{ type: "key", id: "keyboard", actions }] });
  }
  async press(x, y) {
    const steps = [{ type: "pointerMove", duration: 0, x: Math.round(x), y: Math.round(y) }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }];
    await this.ask("POST", "/actions", { actions: [{ type: "pointer", id: "pointer", parameters: { pointerType: this.phone ? "touch" : "mouse" }, actions: steps }] });
  }

  size(width, height) { return this.ask("POST", "/window/rect", { width, height }); }
  async png(name) {
    const png = await this.seen?.(this) || Buffer.from(await this.ask("GET", "/screenshot"), "base64");
    if (name) {
      fs.mkdirSync(path.dirname(name), { recursive: true });
      fs.writeFileSync(name, png);
    }
    return png;
  }
  async pdf() { return Buffer.from(await this.ask("POST", "/print", { background: true }), "base64"); }
}
