// A local server that answers like GitHub Pages: the folder docs below /Murmur/, gzip, parts of a file, and 404.html for the rest.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

export const DOCS = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../docs");
const TYPES = {
  html: "text/html; charset=utf-8", css: "text/css; charset=utf-8", js: "application/javascript; charset=utf-8", json: "application/json",
  svg: "image/svg+xml", woff2: "font/woff2", mp3: "audio/mpeg", ico: "image/vnd.microsoft.icon", png: "image/png",
};
const TEXT = /^(html|css|js|json|svg|xml|txt|md)$/;

/* A page asked for with ?watch gets this script before all others. It notes errors, and it takes the place of the clipboard, so
   that a test can refuse a copy and no test touches a person's clipboard. With ?watch&full the browser refuses to store. */
function watch() {
  window.__errors = [];
  window.__clip = [];
  window.__copy = "ok";
  addEventListener("error", e => {
    const at = e.target;
    __errors.push(at && at !== window ? "not loaded: " + (at.src || at.href || at.tagName) : `${e.message} (${e.filename}:${e.lineno})`);
  }, true);
  addEventListener("unhandledrejection", e => __errors.push("unhandled: " + e.reason));
  for (const kind of ["error", "warn"]) {
    const old = console[kind];
    console[kind] = (...all) => { __errors.push(all.join(" ")); old.apply(console, all); };
  }
  const writeText = async text => {
    if (__copy === "refuse") throw new Error("refused");
    __clip.push(text);
  };
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
  if (/[?&]full\b/.test(location.search)) Storage.prototype.setItem = () => { throw new Error("full"); };
}

export async function serve({ docs = DOCS, port = 0 } = {}) {
  const log = [];       // every answer: { status, path, url, at }
  const change = {};    // change[path] = (send, real) => ... takes the place of an answer
  const server = http.createServer((ask, answer) => {
    const { pathname, searchParams } = new URL(ask.url, "http://here");
    const send = (status, body, head = {}) => {
      log.push({ status, path: pathname, url: ask.url, at: Date.now() });
      answer.writeHead(status, { "cache-control": "max-age=600", ...head });
      answer.end(ask.method === "HEAD" ? undefined : body);
    };
    const real = () => {
      let name = "", body = null;
      if (pathname.startsWith("/Murmur/")) {
        name = decodeURIComponent(pathname.slice("/Murmur/".length)) || "index.html";
        const file = path.resolve(docs, name);
        if (file.startsWith(path.resolve(docs) + path.sep)) try { body = fs.readFileSync(file); } catch { /* 404 below */ }
      }
      if (!body) return send(404, gzipSync(fs.readFileSync(path.join(docs, "404.html"))), { "content-type": TYPES.html, "content-encoding": "gzip" });
      const kind = name.split(".").pop(), head = { "content-type": TYPES[kind] || "text/plain; charset=utf-8" };
      if (name === "index.html" && searchParams.has("watch"))
        body = Buffer.from(body.toString("utf8").replace('<meta charset="utf-8">', `$&<script>(${watch})()</script>`));
      if (TEXT.test(kind)) return send(200, gzipSync(body), { ...head, "content-encoding": "gzip" });
      const part = /^bytes=(\d+)-(\d*)$/.exec(ask.headers.range || "");
      if (!part) return send(200, body, { ...head, "accept-ranges": "bytes" });
      const from = +part[1], to = Math.min(part[2] ? +part[2] : Infinity, body.length - 1);
      if (from > to) return send(416, "", { "content-range": `bytes */${body.length}` });
      send(206, body.subarray(from, to + 1), { ...head, "accept-ranges": "bytes", "content-range": `bytes ${from}-${to}/${body.length}` });
    };
    if (change[pathname]) change[pathname](send, real); else real();
  });
  await new Promise((done, fail) => server.once("error", fail).listen(port, "127.0.0.1", done));
  return {
    base: `http://localhost:${server.address().port}/Murmur/`, port: server.address().port, log, change,
    close() { server.close(); server.closeAllConnections(); },
  };
}

// node serve.mjs [PORT]    to look at the site by hand
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { base } = await serve({ port: Number(process.argv[2]) || 0 });
  console.log(base);
}
