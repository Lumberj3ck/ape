// A sandboxed headless Chrome whose pages get no network, only the files given here.
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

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
const CSP = "default-src 'none'; script-src 'self' 'unsafe-inline' 'unsafe-eval' blob:; style-src 'self' 'unsafe-inline'; img-src data: blob:; font-src data:; worker-src blob:; connect-src 'self' data: blob:";

/** Opens a page made of `files`, a map from name to [type, text]. */
export async function openPage(files) {
  const { browserContextId } = await send("Target.createBrowserContext");
  await send("Browser.grantPermissions", { origin: PAGE, browserContextId, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });
  const { targetId } = await send("Target.createTarget", { url: "about:blank", browserContextId, width: 1200, height: 800 });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const cdp = (method, params) => send(method, params, sessionId);
  const errors = [];
  let paused, stage = "";
  const loaded = new Promise((r) => listeners.set(sessionId, ({ method, params }) => {
    if (method === "Page.loadEventFired") r();
    if (method === "Runtime.exceptionThrown") errors.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    if (method === "Runtime.consoleAPICalled" && params.args[0]?.value === "stage") stage = params.args[1].value;
    if (method === "Debugger.paused") paused?.(params.callFrames);
    if (method === "Fetch.requestPaused") {
      const file = params.request.url.startsWith(PAGE) ? files[params.request.url.slice(PAGE.length)] : null;
      (file ? cdp("Fetch.fulfillRequest", { requestId: params.requestId, responseCode: 200, responseHeaders: [{ name: "Content-Type", value: file[0] + "; charset=utf-8" }, { name: "Content-Security-Policy", value: CSP }], body: Buffer.from(file[1]).toString("base64") })
        : cdp("Fetch.failRequest", { requestId: params.requestId, errorReason: "BlockedByClient" })).catch(() => {});
    }
  }));
  await cdp("Fetch.enable", { patterns: [{ urlPattern: "*" }] });
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Page.navigate", { url: PAGE });
  await loaded;
  return {
    /** Script errors so far. */
    errors,
    async evaluate(expression) {
      const r = await cdp("Runtime.evaluate", { awaitPromise: true, returnByValue: true, expression });
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
      return r.result.value;
    },
    /** What a page that no longer answers is doing. */
    async stuck() {
      const frames = new Promise((r) => { paused = r; setTimeout(r, 20000, []); });
      cdp("Debugger.enable").then(() => cdp("Debugger.pause")).catch(() => {});
      return `during: ${stage}\n` + (await frames).slice(0, 12).map((f) => `at ${f.functionName || "?"} (${f.url}:${f.location.lineNumber + 1}:${f.location.columnNumber + 1})`).join("\n");
    },
    close() { listeners.delete(sessionId); send("Target.disposeBrowserContext", { browserContextId }).catch(() => {}); },
  };
}

export async function closeBrowser() {
  const gone = new Promise((r) => chrome.once("exit", r));
  chrome.kill();
  await gone;
  await rm(profile, { recursive: true, force: true, maxRetries: 5 });
}
