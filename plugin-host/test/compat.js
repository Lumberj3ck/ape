// Loads real community plugins in a sandboxed Chrome and reports what fails.
//   node test/compat.js <folder of ID.js.txt, ID.manifest.json, ID.styles.css> [out.json] [id ...]
import { spawn } from "node:child_process";
import { readFile, readdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "esbuild";

const [dir, out, ...only] = process.argv.slice(2);
const bundle = async (entry) => (await build({ entryPoints: [new URL(entry, import.meta.url).pathname], bundle: true, write: false, format: "iife", target: "es2022" })).outputFiles[0].text;
const libraries = Object.fromEntries(await Promise.all(["mermaid.js", "prism.js", "pdf.js", "mathjax.js"].map(async (f) => [f, await readFile(new URL(`../dist/${f}`, import.meta.url), "utf8")])));
const [host, exercise] = await Promise.all([bundle("../src/main.js"), bundle("exercise.js")]);
const ids = (await readdir(dir)).filter((f) => f.endsWith(".js.txt")).map((f) => f.slice(0, -7)).filter((id) => !only.length || only.includes(id));

const profile = await mkdtemp(join(tmpdir(), "vellum-compat-"));
// Chrome keeps its own sandbox; plugins additionally get no network at all.
const chrome = spawn("google-chrome", ["--headless=new", `--user-data-dir=${profile}`, "--remote-debugging-port=0", "--no-first-run", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-extensions", "--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const wsUrl = await new Promise((yes, no) => {
  let text = "";
  chrome.stderr.on("data", (d) => { text += d; const m = /DevTools listening on (\S+)/.exec(text); if (m) yes(m[1]); });
  chrome.on("exit", () => no(new Error("Chrome exited:\n" + text)));
});
const ws = new WebSocket(wsUrl), waiting = new Map(), listeners = new Map();
await new Promise((r) => (ws.onopen = r));
let next = 0;
const send = (method, params = {}, sessionId) => new Promise((yes, no) => { waiting.set(++next, { yes, no }); ws.send(JSON.stringify({ id: next, method, params, sessionId })); });
ws.onmessage = ({ data }) => {
  const m = JSON.parse(data);
  if (m.id) { const w = waiting.get(m.id); waiting.delete(m.id); m.error ? w.no(new Error(m.error.message)) : w.yes(m.result); }
  else listeners.get(m.sessionId)?.(m);
};

const PAGE = "https://vellum.test/";
const CSP = "default-src 'none'; script-src 'self' 'unsafe-inline' 'unsafe-eval' blob:; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; worker-src blob:; connect-src 'self' data: blob:";
async function run(id) {
  const file = (ext) => readFile(join(dir, `${id}.${ext}`), "utf8").catch(() => null);
  const [code, manifest, css] = await Promise.all([file("js.txt"), file("manifest.json"), file("styles.css")]);
  const pages = { "": ["text/html", "<!doctype html><title>t</title><body></body><script src=host.js></script><script src=exercise.js></script>"], "host.js": ["text/javascript", host], "exercise.js": ["text/javascript", exercise], "plugin.js": ["text/plain", code], "styles.css": ["text/plain", css ?? ""] };
  const { browserContextId } = await send("Target.createBrowserContext");
  await send("Browser.grantPermissions", { origin: PAGE, browserContextId, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });
  const { targetId } = await send("Target.createTarget", { url: "about:blank", browserContextId, width: 1200, height: 800 });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const cdp = (method, params) => send(method, params, sessionId);
  const startup = [];
  const loaded = new Promise((r) => listeners.set(sessionId, ({ method, params }) => {
    if (method === "Page.loadEventFired") r();
    if (method === "Runtime.exceptionThrown") startup.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    if (method === "Fetch.requestPaused") {
      const name = params.request.url.startsWith(PAGE) ? params.request.url.slice(PAGE.length) : null;
      const page = pages[name] ?? (name in libraries ? ["text/javascript", libraries[name]] : null);
      (page ? cdp("Fetch.fulfillRequest", { requestId: params.requestId, responseCode: 200, responseHeaders: [{ name: "Content-Type", value: page[0] + "; charset=utf-8" }, { name: "Content-Security-Policy", value: CSP }], body: Buffer.from(page[1]).toString("base64") })
        : cdp("Fetch.failRequest", { requestId: params.requestId, errorReason: "BlockedByClient" })).catch(() => {});
    }
  }));
  try {
    await cdp("Fetch.enable", { patterns: [{ urlPattern: "*" }] });
    await cdp("Page.enable");
    await cdp("Runtime.enable");
    await cdp("Page.navigate", { url: PAGE });
    await loaded;
    if (startup.length) return { id, loaded: false, errors: startup.map((message) => ({ stage: "runtime", message })) };
    const meta = { name: id, version: "1.0.0", minAppVersion: "1.0.0", author: "", description: "", ...JSON.parse(manifest ?? "{}"), id };
    const call = cdp("Runtime.evaluate", { awaitPromise: true, returnByValue: true, expression: `(async () => exercise(${JSON.stringify(meta)}, await (await fetch("plugin.js")).text(), await (await fetch("styles.css")).text()))()` });
    const r = await Promise.race([call, new Promise((yes) => setTimeout(yes, 45000, null))]);
    if (!r) return { id, loaded: false, errors: [{ stage: "hang", message: "The page stopped responding" }] };
    if (r.exceptionDetails) return { id, loaded: false, errors: [{ stage: "harness", message: r.exceptionDetails.exception?.description ?? r.exceptionDetails.text }] };
    return r.result.value;
  } finally {
    listeners.delete(sessionId);
    send("Target.disposeBrowserContext", { browserContextId }).catch(() => {});
  }
}

const results = [], queue = [...ids];
try {
  await Promise.all(Array.from({ length: 5 }, async () => { for (let id; (id = queue.shift()); ) results.push(await run(id).catch((e) => ({ id, loaded: false, errors: [{ stage: "harness", message: e.message }] }))); }));
} finally {
  const gone = new Promise((r) => chrome.once("exit", r));
  chrome.kill();
  await gone;
  await rm(profile, { recursive: true, force: true, maxRetries: 5 });
}
const loaded = results.filter((r) => r.loaded), clean = loaded.filter((r) => !r.errors.length);
console.log(`${results.length} plugins: ${loaded.length} load, ${clean.length} run with no errors`);
if (out) await writeFile(out, JSON.stringify(results, null, 1));
const groups = Map.groupBy(results.flatMap((r) => r.errors.map((e) => ({ id: r.id, ...e }))), (e) => e.message.replace(/\d+/g, "N").slice(0, 140));
for (const [message, list] of [...groups].sort((a, b) => new Set(b[1].map((e) => e.id)).size - new Set(a[1].map((e) => e.id)).size).slice(0, 45)) {
  const who = [...new Set(list.map((e) => e.id))];
  console.log(`${String(who.length).padStart(3)}  ${message}\n       ${list[0].stage} | ${who.slice(0, 4).join(", ")}`);
}
process.exit(0);
