// What the page does beyond reading: copying, ticking steps, the recording, one word that changes, the logo and the search.
// Without this file, one click selects a command, the boxes can be ticked, the logo opens, and the browser's own player
// plays the recording. What the website must have: ../website.md.
"use strict";
const $ = id => document.getElementById(id);
const root = document.documentElement, told = $("told");
const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
const mac = /Mac/.test(navigator.platform), finger = matchMedia("(hover: none) and (pointer: coarse)");
const dark = () => matchMedia("(prefers-color-scheme: dark)").matches;
const style = getComputedStyle(root);
const settle = style.getPropertyValue("--settle").trim(), land = style.getPropertyValue("--land").trim();
const out = "cubic-bezier(.22, 1, .36, 1)";

function make(tag, properties = {}, ...inside) {
  const e = Object.assign(document.createElement(tag), properties);
  e.append(...inside);
  return e;
}
// Two icons in one place. The class "on" at the parent shows the second.
function icons(first, second) {
  const box = make("span", { className: "swap" });
  box.setAttribute("aria-hidden", "true");
  box.innerHTML = [first, second].map(d => `<svg viewBox="0 0 24 24"><path d="${d}"/></svg>`).join("");
  return box;
}
// Things are kept only here, and only two: murmur-steps and murmur-slash
const kept = {
  get(name) { try { return localStorage.getItem(name); } catch { return null; } },
  set(name, value) {
    try {
      if (value) localStorage.setItem(name, value); else localStorage.removeItem(name);
      return true;
    } catch { return false; }
  },
};

/* One text becomes another: letters that both have slide to their new place, the others fade. The real text changes at once and
   stays one piece for screen readers; the letters that move are a second layer, which is removed at the end. */
function places(e) {
  const text = e.firstChild, box = e.getBoundingClientRect(), range = document.createRange();
  const scale = box.width && Math.abs(box.width / e.offsetWidth - 1) > .01 ? box.width / e.offsetWidth : 1;
  return [...text.data].map((letter, i) => {
    range.setStart(text, i);
    range.setEnd(text, i + 1);
    const r = range.getBoundingClientRect();
    return { letter, x: (r.left - box.left) / scale, y: (r.top - box.top) / scale, w: r.width / scale };
  });
}
// The longest row of letters that both texts have in the same order, as pairs of places
function shared(a, b) {
  const n = [...Array(a.length + 1)].map(() => Array(b.length + 1).fill(0));
  for (let i = a.length; i--;) for (let j = b.length; j--;)
    n[i][j] = a[i] === b[j] ? n[i + 1][j + 1] + 1 : Math.max(n[i + 1][j], n[i][j + 1]);
  const pairs = [];
  for (let i = 0, j = 0; i < a.length && j < b.length;)
    if (a[i] === b[j]) pairs.push([i++, j++]); else if (n[i + 1][j] > n[i][j + 1]) i++; else j++;
  return pairs;
}
const moving = new Map();
// `sweep`: the lime marker runs in (true) or out (false) under the word, and its edge turns the letters to ink
function morph(e, text, wrong = {}, sweep) {
  const before = e.firstChild.data, now = moving.get(e);
  if (before === text) return;
  if (now && now.from === text) {      // on its way from there: turn round
    [now.from, now.to] = [now.to, now.from];
    e.firstChild.data = text;
    now.parts.forEach(a => a.reverse());
    return now.end();
  }
  now?.stop();
  const old = calm() ? null : places(e), was = e.offsetWidth;
  e.firstChild.data = text;
  if (!old || !e.offsetWidth) return;
  const next = places(e), parts = [];
  const layers = Array.from({ length: sweep !== undefined && dark() ? 2 : 1 }, () => make("span", { className: "letters" }));
  const pairs = shared(before.toLowerCase(), text.toLowerCase());
  const top = next[0].y;
  const put = (p, i, name, lined = wrong[name]?.includes(i)) => {
    const twins = layers.map(layer => {
      const s = make("span", { textContent: p.letter });
      s.style.left = p.x + "px";
      s.style.top = p.y - top + "px";
      if (lined) s.append(line(p.w));
      layer.append(s);
      return s;
    });
    const go = (frames, options, at = s => s) => { twins.forEach(s => parts.push(at(s).animate(frames, { fill: "both", ...options }))); return go; };
    return go;
  };
  for (const [i, j] of pairs) {
    const move = `translate(${old[i].x - next[j].x}px, ${old[i].y - next[j].y}px)`;
    const slide = { duration: 420, easing: settle };
    const [a, b] = [!!wrong[before]?.includes(i), !!wrong[text]?.includes(j)];
    const go = put(next[j], j, text, a || b)([{ transform: move }, { transform: "none" }], slide);
    if (a !== b) go([{ opacity: +a }, { opacity: +b }], { duration: 120 }, s => s.lastChild);
    if (before[i] !== text[j]) {       // d and D: both slide, one fades into the other
      go([{ opacity: 0 }, { opacity: 1 }], { duration: 160 });
      const back = `translate(${next[j].x - old[i].x}px, ${next[j].y - old[i].y}px)`;
      put(old[i], i, before)([{ transform: "none", opacity: 1 }, { opacity: 0, offset: .38 }, { transform: back, opacity: 0 }], slide);
    }
  }
  old.forEach((p, i) => pairs.some(q => q[0] === i) || put(p, i, before)([{ opacity: 1 }, { opacity: 0 }], { duration: 120 }));
  next.forEach((p, j) => pairs.some(q => q[1] === j)
    || put(p, j, text)([{ opacity: 0, transform: "translateY(.15em)" }, { opacity: 1, transform: "none" }], { duration: 180, delay: 60, easing: out }));
  layers.forEach(layer => { layer.setAttribute("aria-hidden", "true"); e.append(layer); });
  if (sweep !== undefined) {           // the marker reaches from .01em before the word to .1em behind it, see .giant::before
    const em = parseFloat(getComputedStyle(e).fontSize), now = e.offsetWidth, long = (sweep ? now : was) + .11 * em;
    const run = (at, frames, more) => parts.push(at.animate(sweep ? frames : frames.reverse(), { duration: 420, easing: out, fill: "both", ...more }));
    run(e, [{ transform: "scaleX(0)" }, { transform: `scaleX(${long / (now + .11 * em)})` }], { pseudoElement: "::before" });
    if (layers[1]) run(layers[1], [0, long].map(x => ({ clipPath: `inset(-1em ${now + .01 * em - x}px -1em -1em)` })));
  }
  e.classList.add("moving");
  const state = {
    from: before, to: text, parts, turn: 0,
    stop() {
      parts.forEach(a => a.cancel());
      layers.forEach(layer => layer.remove());
      e.classList.remove("moving");
      if (moving.get(e) === state) moving.delete(e);
    },
    end() {
      const turn = ++state.turn;
      Promise.all(parts.map(a => a.finished)).then(() => { if (turn === state.turn) state.stop(); }, () => {});
    },
  };
  moving.set(e, state);
  state.end();
}
// An ink line under a wrong letter
function line(width) {
  const u = make("i", { className: "under" });
  u.style.cssText = `left: .027em; top: .92em; width: calc(${width}px - .035em)`;
  return u;
}
addEventListener("resize", () => moving.forEach(m => m.stop()));

// To a place on this page: the heading gets the focus, so that reading goes on from there
function jump(hash, mark) {
  const place = $(hash.slice(1));
  if (!place) return false;
  if (place.matches("details")) place.open = true;
  const heading = place.querySelector("h1, h2, h3, dt, summary") || place;
  if (location.hash !== hash) history.pushState(null, "", hash);
  place.scrollIntoView();
  if (!heading.matches("summary")) heading.tabIndex = -1;
  heading.focus({ preventScroll: true });
  if (mark) {
    document.querySelector(".found")?.classList.remove("found");
    heading.classList.add("found");
    setTimeout(() => heading.classList.remove("found"), 2000);
  }
  return true;
}
const plain = e => !(e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || e.button);

/* Copy. The button answers at once. Only the browser knows whether it worked, so nothing is said aloud before that, and if
   it did not work, the picture goes back. */
for (const box of document.querySelectorAll(".cmd")) {
  const code = box.querySelector("code"), word = make("span", { className: "word" }, "Copy");
  const face = make("span", {}, word.firstChild);
  word.append(face);
  const button = make("button", { type: "button", className: "copy" },
    icons("M9 9h11v11H9zM15 9V4H4v11h5", "M4 12.5l5.5 5.5L20 7"), word);
  const tick = box.parentNode.querySelector(".tick"), trouble = make("p", { className: "trouble", hidden: true });
  let number = 0, timer;
  button.setAttribute("aria-label", "Copy the command " + code.textContent.slice(0, 40));
  const show = (text, on) => { morph(face, text); button.classList.toggle("on", on); };
  button.addEventListener("click", async () => {
    const mine = ++number;
    const near = tick?.classList.contains("near");
    clearTimeout(timer);
    trouble.hidden = true;
    told.textContent = "";
    show("Copied", true);
    tick?.classList.add("near");
    try {
      await navigator.clipboard.writeText(code.textContent);
      if (mine !== number) return;
      told.textContent = "Copied";
    } catch {
      if (mine !== number) return;
      getSelection().selectAllChildren(code);
      show("Selected", false);
      if (!near) tick?.classList.remove("near");
      told.textContent = trouble.textContent = "The browser did not allow copying. "
        + (finger.matches ? "Hold a finger on the command, then choose Copy." : `The command is selected, press ${mac ? "Cmd" : "Ctrl"}+C.`);
      trouble.hidden = false;
    }
    timer = setTimeout(() => { show("Copy", false); told.textContent = ""; }, 4000);
  });
  box.append(button);
  (tick || box).after(trouble);
}

/* The three steps. A tick is what the visitor says, so copying never sets one. */
const install = $("install"), ticks = [1, 2, 3].map(n => $("did-" + n));
const count = $("count"), note = $("kept"), clear = $("clear");
const number = () => ticks.filter(t => t.checked).length;
const words = n => n === 3 ? "All three steps ticked. Next: " : n ? n + " of 3 steps ticked" : "Tick a step when you have done it";
const cannot = "This browser cannot keep your ticks. They stay until you close the page.";
function counted(quiet) {
  const n = number(), link = count.querySelector("a");
  if (link || n === 3 || quiet) {
    moving.get(count)?.stop();
    count.replaceChildren(words(n));
    if (n === 3) count.append(make("a", { href: "#dictate", textContent: "try dictation" }));
    if (!quiet && !calm()) count.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, delay: n === 3 ? 440 : 0, fill: "backwards" });
  } else morph(count, words(n));
  note.parentNode.classList.toggle("none", !n);
}
function restore() {                   // from the last visit or from another tab: without movement
  const were = kept.get("murmur-steps") || "000";
  install.classList.add("still");
  ticks.forEach((t, i) => { t.checked = were[i] === "1"; });
  counted(true);
  requestAnimationFrame(() => requestAnimationFrame(() => install.classList.remove("still")));
}
let soon;
function keep() {
  const now = ticks.map(t => +t.checked).join("");
  const fine = kept.set("murmur-steps", now === "000" ? "" : now);
  note.firstChild.data = fine ? "Your ticks are kept only in this browser. " : cannot + " ";
  return fine;
}
ticks.forEach((t, i) => t.addEventListener("change", () => {
  const trouble = t.closest("li").querySelector(".trouble");
  document.querySelectorAll(".steps .trouble").forEach(p => { p.hidden = true; });
  t.parentNode.classList.remove("near");
  if (t.checked && !calm()) t.nextElementSibling.animate([{ transform: "scale(.92)" }, { transform: "none" }], { duration: 240, delay: 180, easing: land, fill: "backwards" });
  counted();
  let news = words(number()) + (number() === 3 ? "try dictation" : "");
  if (!keep()) {
    trouble.textContent = cannot;
    trouble.hidden = false;
    news += ". " + cannot;
  }
  clearTimeout(soon);                  // first a screen reader says that the box is ticked
  soon = setTimeout(() => { told.textContent = news; }, 400);
}));
clear.addEventListener("click", () => {
  ticks.forEach(t => { t.checked = false; t.parentNode.classList.remove("near"); });
  counted();
  clearTimeout(soon);
  count.focus({ preventScroll: true });   // the button is about to vanish, and the first box may be far away
  told.textContent = words(0) + (keep() ? "" : ". " + cannot);
  if (note.firstChild.data.startsWith(cannot)) note.parentNode.classList.remove("none");
});
count.addEventListener("click", e => { if (e.target.matches("a") && plain(e) && jump("#dictate")) e.preventDefault(); });
addEventListener("storage", e => { if (e.key === "murmur-steps" || e.key === null) restore(); });
count.parentNode.hidden = note.hidden = false;
count.tabIndex = -1;
restore();

/* The recording */
const sound = $("sound"), play = $("play"), seek = $("seek"), clock = $("clock"), mute = $("mute");
const phrases = [...document.querySelectorAll(".phrase")], length = 11;
let place = length, wanted = 0;
function show(seconds) {
  place = Math.min(length, seconds);
  for (const p of phrases) {
    const { from, to, start, end } = p.dataset;
    const part = (a, b) => 100 * Math.min(1, Math.max(0, (place - a) / (b - a))) + "%";
    p.style.setProperty("--sound", part(+from, +to));
    p.style.setProperty("--words", part(+start, +end));
  }
  seek.value = place;
  seek.style.setProperty("--at", 100 * place / length + "%");
  clock.textContent = place.toFixed(1) + " s";
  seek.setAttribute("aria-valuetext", place.toFixed(1) + " of 11 seconds");
}
function follow() {
  if (sound.paused || sound.ended) return;
  show(sound.currentTime);
  requestAnimationFrame(follow);
}
function face(on) {
  play.classList.toggle("on", on);
  play.querySelector(".word").textContent = on ? "Pause" : "Play the recording";
}
sound.controls = false;
sound.hidden = true;
play.hidden = seek.hidden = clock.hidden = false;
play.addEventListener("click", async () => {
  const mine = ++wanted, on = !play.classList.contains("on");
  face(on);
  mute.hidden = true;
  if (!on) return sound.pause();
  try {
    if (sound.error) sound.load();
    if (place >= length - 0.1) place = 0;
    sound.currentTime = place;
    await sound.play();
  } catch {
    if (mine !== wanted) return;
    face(false);
    told.textContent = mute.textContent = "The recording cannot be played.";
    mute.hidden = false;
  }
});
sound.addEventListener("play", () => { face(true); follow(); });
sound.addEventListener("pause", () => face(false));
sound.addEventListener("ended", () => { face(false); show(length); });   // not every browser says "pause" at the end
seek.addEventListener("input", () => {
  show(+seek.value);
  if (sound.readyState) sound.currentTime = place;
});

/* The wrong word */
const giant = $("giant"), turn = $("turn"), who = $("who"), read = "dorogomilov", wrote = "Dargomolev";
const wrong = { [read]: [], [wrote]: [1, 6, 8] };
function under() {                     // in em, so that it still fits after a change of size
  giant.querySelectorAll(":scope > .under").forEach(u => u.remove());
  const size = parseFloat(getComputedStyle(giant).fontSize), all = places(giant);
  for (const i of wrong[giant.firstChild.data]) {
    const u = line(0);
    u.style.left = all[i].x / size + .027 + "em";
    u.style.top = (all[i].y - all[0].y) / size + .92 + "em";
    u.style.width = all[i].w / size - .035 + "em";
    u.setAttribute("aria-hidden", "true");
    giant.append(u);
  }
}
function word(text) {
  const heard = text === wrote;
  giant.classList.toggle("wrote", heard);
  morph(giant, text, wrong, heard);
  under();
  who.textContent = heard ? "Murmur wrote" : "Read aloud";
  turn.textContent = heard ? "Show what was read" : "Show what Murmur wrote";
  told.textContent = who.textContent + ": " + text;
}
document.querySelector(".closeup").hidden = true;
$("word").hidden = false;
turn.addEventListener("click", () => word(giant.firstChild.data === read ? wrote : read));
new IntersectionObserver((seen, watch) => {
  if (!seen[0].isIntersecting) return;
  watch.disconnect();
  document.fonts.ready.then(under);
}, { rootMargin: "600px" }).observe(giant);

/* The header. Over the opening it has its colour, further down that of the page. */
new IntersectionObserver(seen => document.body.classList.toggle("past", !seen.at(-1).isIntersecting),
  { rootMargin: "-72px 0px 0px" }).observe(document.querySelector(".opening"));

/* The logo opens: the four pieces of the mark travel to the features. The browser itself opens and closes the sheet. */
const overview = $("overview"), logo = document.querySelector(".name");
const pieces = [...logo.querySelectorAll(".mark path")], spots = [...overview.querySelectorAll(".spot")];
let flight = 0;
function fly(open) {
  const mine = ++flight;
  if (calm() || overview.classList.contains("at-once")) {
    spots.forEach(s => s.firstElementChild.getAnimations().forEach(a => a.cancel()));
    return overview.classList.remove("flying");
  }
  overview.classList.add("flying");
  overview.style.setProperty("--piece", getComputedStyle(pieces[0]).fill);
  const flights = spots.map((spot, i) => {
    const piece = spot.firstElementChild, from = pieces[i].getBoundingClientRect(), way = piece.getAnimations()[0];
    const now = way && getComputedStyle(piece).transform;
    way?.cancel();
    const to = piece.getBoundingClientRect();
    const home = `translate(${from.x + from.width / 2 - to.x - to.width / 2}px, ${from.y + from.height / 2 - to.y - to.height / 2}px) scale(${from.width / to.width}, ${from.height / to.height})`;
    return piece.animate([{ transform: now || (open ? home : "none") }, { transform: open ? "none" : home }],
      { duration: open ? 280 : 200, easing: open ? settle : "cubic-bezier(.5, 0, .3, 1)", fill: "both" });
  });
  Promise.all(flights.map(f => f.finished)).then(() => {
    if (mine !== flight) return;
    flights.forEach(f => f.cancel());
    overview.classList.remove("flying");
  }, () => {});
}
if (overview.showPopover) {
  overview.addEventListener("beforetoggle", e => {
    const open = e.newState === "open";
    logo.classList.toggle("on", open);
    if (open) { atOnce(search, shut); requestAnimationFrame(() => overview.matches(":popover-open") && fly(true)); } else fly(false);
  });
  overview.addEventListener("click", e => {
    const link = e.target.closest("a");
    if (!link || !plain(e)) return;
    overview.hidePopover();
    if (link.hash && link.host === location.host && jump(link.hash)) e.preventDefault();
  });
  // Safari does not do it, and Escape gives the focus back to where it was. A finger or a mouse needs no ring.
  logo.addEventListener("click", e => { if (document.activeElement !== logo) logo.focus({ preventScroll: true, focusVisible: !e.detail }); });
  addEventListener("focusin", e => { if (!overview.contains(e.target) && e.target !== logo && overview.matches(":popover-open")) overview.hidePopover(); });
} else {                               // an old browser: the logo leads to the top
  logo.setAttribute("aria-label", "Murmur, to the top of the page");
  logo.addEventListener("click", () => scrollTo(0, 0));
}

/* The search. The list is asked for once, when somebody reaches for the search. Words that are typed go nowhere. */
const search = $("find"), open = $("open"), field = $("field"), ask = $("ask"), sheet = $("sheet");
const hits = $("hits"), hints = $("hints"), notice = $("notice"), slash = $("slash"), bar = $("top");
const docs = "https://github.com/PranavDharanipathy/Murmur/blob/main/docs/";
let list, find, failed, late, drawn, spoken, entered, chosen = -1;
const finding = () => root.classList.contains("finding");

function need() {                      // one request for all who ask; after a failure it may be tried again
  return list ??= get().then(x => { find = x; failed = false; }, () => { list = undefined; failed = true; }).then(() => {
    if (!finding()) return;
    draw();
    if (find && entered && entered === ask.value) enter();   // Enter was pressed while the list was on its way
    entered = "";
  });
}
// The list may be newer than a page that has been open for long. It is used all the same, without the places that this page lacks.
async function get() {
  const answer = await fetch(search.dataset.index, { cache: failed === undefined ? "force-cache" : "reload", signal: AbortSignal.timeout(10000) });
  if (!answer.ok) throw Error(answer.status);
  const { p, e } = await answer.json();
  return ready({ p, e: e.filter(x => x[0] || $(x[1])) });
}
// The words of a text: small letters, without accents
const cut = s => s.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().match(/[a-z0-9]+/g) || [];
const idle = new Set("a an and are as at be but by can do does for from has have how i if in into is it its my of on or out so than that the their them then there these they this to was were what where which why will with you your".split(" "));

// How many slips lie between `a` and `b`, or the start of `b`: a wrong, missing, extra or swapped letter
function slips(a, b, most) {
  let old = [], row = Array.from({ length: b.length + 1 }, (_, j) => j);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    for (let j = 1; j <= b.length; j++) {
      next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] !== b[j - 1]));
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) next[j] = Math.min(next[j], old[j - 2] + 1);
    }
    if (Math.min(...next) > most) return 9;
    old = row;
    row = next;
  }
  return Math.min(...row.slice(Math.max(0, a.length - most)));
}
// Entries: [page, anchor, title, excerpt, other words]. Page 0 is this one. Before a | stand the words of data-find.
function ready({ p: pages, e: entries }) {
  const where = new Map();             // word -> Map(entry -> weight of its best field)
  entries.forEach((e, n) => [[e[2], 8], [/^[^|]*(?=\|)/.exec(e[4])?.[0] || "", 9], [/^[^ |]+(?=.*\|)/.exec(e[4])?.[0] || "", 12], [e[3], 2], [e[4], 1]].forEach(([text, weight]) => {
    for (const w of cut(text)) {
      if (!where.has(w)) where.set(w, new Map());
      const found = where.get(w);
      if (!(found.get(n) >= weight)) found.set(n, weight);
    }
  }));
  // Whether it runs is asked most. This page answers it, the guide for programmers only seems to.
  const worth = entries.map(e => e[0] ? e[0] === pages.length ? .5 : 1 : $(e[1]).closest(".fit") ? 3 : 1.5);
  const known = [...where.keys()], titles = entries.map(e => cut(e[2]).join(" ")), seen = new Map();

  function one(q, last) {
    const found = new Map(), near = [];
    const add = (w, f) => { for (const [n, weight] of where.get(w)) found.set(n, Math.max(found.get(n) || 0, f * weight)); };
    for (const w of known) {
      if (w === q) add(w, 1);
      else if (w.startsWith(q) && (last || q.length > 2)) add(w, .5 + .3 * q.length / w.length);
      else if (q.length > 3 && w.includes(q)) add(w, .3);
    }
    if (!found.size && q.length > 3 && !/\d/.test(q)) {   // 5080 is another card than 5070, not a slip
      const most = q.length > 7 ? 2 : 1;
      for (const w of known) if (w[0] === q[0] && w.length > 2 && Math.abs(w.length - q.length) < 7) {
        const s = slips(q, w, most);
        if (s <= most) { add(w, .4 / s); near.push(w); }
      }
    }
    return { found, near };
  }
  return text => {
    let q = cut(text);
    const sense = q.filter(w => !idle.has(w));
    if (sense.length) q = sense;
    const key = q.join(" ");
    let answer = seen.get(key);
    if (answer) seen.delete(key);
    else {
      const parts = q.map((w, i) => one(w, i === q.length - 1));
      const least = Math.max(1, q.length - (q.length > 2));   // of three or more words one may be missing
      const there = new Set(), groups = [[], [], []];
      let sum = 0;
      const order = entries.map((e, n) => {
        let score = 0, got = 0;
        for (const { found } of parts) if (found.has(n)) { got++; score += found.get(n) * Math.log(1 + entries.length / found.size); }
        if (got < least) return [0, n];
        if (titles[n] === key) score *= 2; else if (titles[n].startsWith(key)) score *= 1.4;
        return [score * got / q.length * worth[n], n];
      }).filter(h => h[0]).sort((a, b) => b[0] - a[0] || a[1] - b[1]);
      for (const [score, n] of order) {   // each place once, at most four of a group and eight in all
        if (score < order[0][0] / 7) break;   // a word somewhere in the text says little if a title has it
        const [page, anchor, title, text] = entries[n], group = groups[Math.min(page, 2)];
        const href = page ? `${docs}${pages[page - 1][0]}.md#${anchor}` : "#" + anchor;
        if (sum === 8 || group.length === 4 || there.has(href)) continue;
        there.add(href);
        group.push({ href, title, text, guide: page > 1 ? pages[page - 1][1] : title.startsWith("--") ? anchor.replace("-", " ") : "", rank: sum++ });
      }
      const names = ["On this page", "Commands and options", "Guides on GitHub"];
      const near = parts.flatMap(p => p.near);
      answer = {
        sum, q, near: new Set(near),
        groups: groups.map((of, i) => ({ name: names[i], of })).filter(g => g.of.length).sort((a, b) => a.of[0].rank - b.of[0].rank),
      };
    }
    seen.set(key, answer);
    if (seen.size > 30) seen.delete(seen.keys().next().value);
    return answer;
  };
}
// The text with the found letters marked: only what was typed, or the whole word after a slip
function marked(text, { q, near }) {
  const inside = [];
  let at = 0;
  for (const { 0: w, index } of text.matchAll(/[\p{L}\p{N}]+/gu)) {
    const small = cut(w).join("");
    let from = 0, to = 0;
    if (near.has(small)) to = w.length;
    else for (const x of q) {
      const i = small === x ? 0 : small.startsWith(x) ? 0 : x.length > 3 ? small.indexOf(x) : -1;
      if (i >= 0 && x.length > to - from) [from, to] = small.length === w.length ? [i, i + x.length] : [0, w.length];
    }
    if (!to) continue;
    inside.push(text.slice(at, index + from), make("mark", { textContent: w.slice(from, to) }));
    at = index + to;
  }
  return [...inside, text.slice(at)];
}
const options = () => [...hits.querySelectorAll("[role=option]")];
function choose(n, look = true) {
  const all = options();
  chosen = all.length ? (n + all.length) % all.length : -1;
  all.forEach((o, i) => o.setAttribute("aria-selected", i === chosen));
  if (chosen < 0) return ask.removeAttribute("aria-activedescendant");
  ask.setAttribute("aria-activedescendant", all[chosen].id);
  if (look) all[chosen].scrollIntoView({ block: "nearest" });
}
function say(...lines) {
  notice.replaceChildren(...lines);
  notice.hidden = false;
}
const commands = () => make("a", { href: docs + "commands.md", textContent: "See all commands and options" });
function draw() {
  cancelAnimationFrame(drawn);
  drawn = 0;
  const text = ask.value, typed = text.trim() !== "";
  clearTimeout(spoken);
  hints.hidden = typed;
  hits.hidden = notice.hidden = true;
  hits.replaceChildren();
  let answer;
  if (typed && find) {
    answer = find(text);
    let n = 0;
    answer.groups.forEach(({ name, of }, i) => {
      const group = make("div", { className: name === "On this page" ? "here" : "" });
      group.setAttribute("role", "group");
      group.setAttribute("aria-labelledby", "group-" + i);
      const title = answer.near.size ? (i ? "" : "Closest matches") : name;
      if (title) group.append(make("p", { className: "group", id: "group-" + i, textContent: title }));
      else group.setAttribute("aria-labelledby", "group-0");
      for (const { href, title, text, guide } of of) {
        const link = make("a", { href, tabIndex: -1 }, make("b", {}, ...marked(title, answer)));
        if (guide) link.append(" ", make("i", { textContent: guide }));
        if (text) link.append(" ", make("small", {}, ...marked(text, answer)));
        const option = make("div", { id: "hit-" + n++ }, link);
        option.setAttribute("role", "option");
        group.append(option);
      }
      hits.append(group);
    });
    hits.hidden = !answer.sum;
    if (!answer.sum) say(make("p", { textContent: `Nothing found for “${text.trim()}”.` }), make("p", {}, commands()));
  } else if (typed && failed) {
    const button = make("button", { type: "button", className: "plainly", textContent: "Try again" });
    button.addEventListener("click", () => { failed = false; ask.focus(); need(); wait(); draw(); });
    say(make("p", { textContent: "The search list could not be loaded." }), make("p", {}, button, commands()));
  } else if (typed && late) say(make("p", { textContent: told.textContent = "Loading the search list" }));
  ask.setAttribute("aria-expanded", !hits.hidden);
  choose(0);
  sheet.querySelector(".inside").scrollTop = 0;
  if (typed && (find || failed)) spoken = setTimeout(() => {
    if (finding()) told.textContent = answer ? answer.sum ? answer.sum + (answer.sum > 1 ? " results" : " result") : notice.firstChild.textContent : notice.firstChild.textContent;
  }, 500);
}
// The keyboard of a phone covers the page without making it smaller: the results end above it
const seen = window.visualViewport;
function fit() { if (finding()) sheet.style.setProperty("--seen", Math.round(seen.height * seen.scale) + "px"); }
seen?.addEventListener("resize", fit);
let waiting;
function wait() {                      // only a list that takes long is worth a word
  clearTimeout(waiting);
  late = false;
  if (!find) waiting = setTimeout(() => { late = true; if (finding() && !find && !failed) draw(); }, 300);
}
function state(on) {
  root.classList.toggle("finding", on);
  open.classList.toggle("on", on);
  open.setAttribute("aria-expanded", on);
  open.setAttribute("aria-label", on ? "Close search" : "Search");
  $("links").inert = on;
  logo.inert = on && narrow.matches;     // the field lies over it
}
const narrow = matchMedia("(max-width: 47.5rem)");
narrow.addEventListener("change", () => { logo.inert = finding() && narrow.matches; });
function atOnce(e, change) {           // without movement
  e.classList.add("at-once");
  change();
  requestAnimationFrame(() => requestAnimationFrame(() => e.classList.remove("at-once")));
}
function grow() {
  if (overview.showPopover && overview.matches(":popover-open")) atOnce(overview, () => overview.hidePopover());
  state(true);
  if (seen) fit();
  ask.focus();
  ask.select();
  entered = "";
  if (failed) failed = false;
  need();
  wait();
  draw();
}
function shut(back, ring = true) {      // the field and its results; `back`: the focus goes to the button
  if (!finding()) return;
  state(false);
  ask.setAttribute("aria-expanded", "false");
  clearTimeout(spoken);
  if (back) open.focus({ preventScroll: true, focusVisible: ring });
}
if (!navigator.connection?.saveData) for (const reach of ["pointerenter", "focus", "pointerdown"]) open.addEventListener(reach, () => { need(); });
open.addEventListener("click", e => finding() ? shut(true, !e.detail) : grow());
ask.addEventListener("input", () => { drawn ||= requestAnimationFrame(draw); });
ask.addEventListener("keydown", e => {
  if (e.isComposing) return;
  if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    if (ask.value) { ask.value = ""; draw(); } else shut(true);
  } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !hits.hidden) {
    e.preventDefault();
    choose(chosen + (e.key === "ArrowDown" ? 1 : -1));
  }
});
field.addEventListener("submit", e => {
  e.preventDefault();
  if (drawn) draw();
  if (find) enter(); else entered = ask.value;
});
function enter() { options()[Math.max(chosen, 0)]?.querySelector("a").click(); }
// A click between the results leaves the focus in the field. The scroll bar keeps its click.
sheet.addEventListener("mousedown", e => { if (!e.target.closest("a, button") && e.offsetX < e.target.clientWidth) e.preventDefault(); });
hits.addEventListener("pointermove", e => {
  if (!e.movementX && !e.movementY) return;   // the results have moved below a mouse that rests
  const n = options().indexOf(e.target.closest("[role=option]"));
  if (n >= 0 && n !== chosen) choose(n, false);
});
sheet.addEventListener("click", e => {
  const link = e.target.closest("a");
  if (!link || !plain(e)) return;
  if (link.host === location.host && $(link.hash.slice(1))) {
    e.preventDefault();
    shut();
    jump(link.hash, true);
  }
});
addEventListener("pointerdown", e => { if (!search.contains(e.target)) shut(); });
search.addEventListener("focusout", () => setTimeout(() => {
  const now = document.activeElement;
  if (document.hasFocus() && now !== document.body && !search.contains(now)) shut();
}));
// Back, forward or another address: nothing may lie over the place that was reached
for (const change of ["popstate", "hashchange"]) addEventListener(change, () => {
  if (finding()) atOnce(search, shut);
  if (overview.showPopover && overview.matches(":popover-open")) atOnce(overview, () => overview.hidePopover());
});

let key = kept.get("murmur-slash") !== "off";
function named() {
  slash.textContent = key ? "Turn off the / key" : "Turn on the / key";
  open.title = `Search (${key ? "/ or " : ""}${mac ? "Cmd" : "Ctrl"}+K)`;
}
slash.addEventListener("click", () => {
  key = !key;
  kept.set("murmur-slash", key ? "" : "off");
  named();
});
addEventListener("keydown", e => {
  if (e.defaultPrevented || e.isComposing || e.altKey) return;
  if (e.key === "Escape" && finding()) return shut(true);
  const control = e.ctrlKey || e.metaKey;
  if (!(control ? e.key.toLowerCase() === "k" && !e.shiftKey : e.key === "/" && key)) return;
  const at = document.activeElement;
  if (at !== ask && at.matches("input:not([type=range], [type=checkbox]), textarea, select, [contenteditable]")) return;
  if (at === ask && !control) return;  // a / that is typed
  e.preventDefault();
  if (finding()) { ask.focus(); ask.select(); } else atOnce(bar, grow);
});
named();
search.hidden = false;
