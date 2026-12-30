/* Not a screen reader. It says what Chrome tells screen readers, through our own bridge, so that listen.mjs can be tried on a
   computer where no screen reader may be started. What NVDA, VoiceOver or Orca make of a page, only they can show. */
import { launch } from "./browsers.mjs";
import { wait } from "./webdriver.mjs";

export async function standIn(options) {
  const browser = await launch("chrome-bridge", options), t = await browser.look("light"), log = [];
  let told = "", last = "", node;                  // node: where the reader is, as a number of the browser
  const ask = (cmd, params = {}) => t.ask("POST", "/goog/cdp/execute", { cmd, params });
  // In the order of the page; the browser gives them in another one
  const tree = async () => {
    const { nodes } = await ask("Accessibility.getFullAXTree"), by = new Map(nodes.map(n => [n.nodeId, n])), all = [];
    const walk = n => { if (!n) return; if (!n.ignored) all.push(n); n.childIds?.forEach(id => walk(by.get(id))); };
    walk(nodes[0]);
    return all;
  };
  const value = (n, name) => n.properties?.find(p => p.name === name)?.value;
  const words = n => {
    const role = { StaticText: "", LabelText: "", heading: "heading level " + value(n, "level")?.value, checkbox: "check box", combobox: "combo box" }[n.role.value] ?? n.role.value;
    const state = n.role.value === "checkbox" ? value(n, "checked")?.value === "true" ? "checked" : "not checked" : value(n, "expanded") ? value(n, "expanded").value ? "expanded" : "collapsed" : "";
    return [n.name?.value, role, state, n.description?.value].filter(Boolean).join(", ");
  };
  const say = text => { if (text) log.push(text); };
  async function news() {
    const now = await t.js(`$("told")?.textContent || ""`);
    if (now && now !== told) say(now);
    told = now;
  }
  // `again`: say it only if it is something else than before, such as a result that has come in the meantime
  async function focus(again) {
    const all = await tree(), at = all.findLast(n => value(n, "focused")?.value);
    if (!at) return;
    const inside = value(at, "activedescendant")?.relatedNodes?.[0]?.backendDOMNodeId, n = inside && all.find(x => x.backendDOMNodeId === inside) || at;
    node = n.backendDOMNodeId;
    const now = words(n);
    if (!again || now !== last) say(now);
    last = now;
  }
  async function move(role, step) {
    const all = await tree(), at = all.findIndex(n => n.backendDOMNodeId === node);
    for (let i = at + step; i >= 0 && i < all.length; i += step) if (all[i].role.value === role) { node = all[i].backendDOMNodeId; return say(words(all[i])); }
    say(`no ${step > 0 ? "next" : "previous"} ${role}`);
  }
  return {
    name: "Stand-in, not a screen reader", version: browser.version(),
    async open(url) { await t.go(url); await ask("Accessibility.enable"); },
    nextHeading: () => move("heading", 1), previousHeading: () => move("heading", -1), nextLink: () => move("link", 1),
    async press(key) { await t.key(...key.split("+").map(k => k === "Space" ? " " : k)); await wait(50); await focus(); await news(); },
    async type(text) { for (const c of text) await t.key(c); await wait(50); await focus(); await news(); },
    async capture(act) { await act(); await focus(true); await news(); },
    lastSpokenPhrase: async () => log.at(-1) || "", spokenPhraseLog: async () => log,
    stop: () => browser.stop(),
  };
}
