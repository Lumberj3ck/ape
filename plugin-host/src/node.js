// The parts of Node.js and Electron that make sense in a page. The rest fails with a clear
// error when called.

import path from "path-browserify";
import EventEmitter from "events";
import * as buffer from "buffer";
import util from "util";
import hashes from "hash.js";
import md5 from "js-md5";
import stream from "stream-browserify";
import zlib from "browserify-zlib";
import assert from "assert";
import { decompress as brotliDecompress } from "brotli/decompress.js";
import { apiVersion } from "./base.js";
import { FS_CONSTANTS, makeFs } from "./fs.js";
import { ciphers } from "./crypto.js";
import { SIGNALS, childProcess, httpModule } from "./programs.js";

const unavailable = (module) => new Proxy(function () {}, {
  get: (target, key) => (key === "bind" ? () => unavailable(module) : key === "prototype" ? target.prototype : typeof key === "symbol" || key === "then" || key === "__esModule" ? undefined : key === "default" ? unavailable(module) : unavailable(`${module}.${String(key)}`)),
  apply: () => { throw new Error(`Not available to plugins: ${module}`); },
  construct: () => { throw new Error(`Not available to plugins: ${module}`); },
});

const cache = new Map();
export function nodeModule(name, backend) {
  name = name.replace(/^node:/, "");
  if (!cache.has(name)) cache.set(name, make(name, backend));
  return cache.get(name);
}

/** A module of which only `known` works. */
const partly = (name, known) => {
  const rest = unavailable(name);
  const module = new Proxy(known, { get: (o, k) => (k === "default" ? module : k in o ? o[k] : rest[k]) });
  return module;
};
const digest = (h) => {
  const out = { update(d, enc) { h.update(typeof d === "string" ? [...buffer.Buffer.from(d, enc)] : [...new Uint8Array(d.buffer ?? d, d.byteOffset, d.byteLength)]); return out; }, digest(enc) { const b = buffer.Buffer.from(h.digest()); return enc ? b.toString(enc) : b; } };
  return out;
};
const algorithm = (n) => { const h = hashes[String(n).toLowerCase().replace("-", "")]; if (!h) throw new Error(`Unsupported hash: ${n}`); return h; };
const cryptoModule = {
  ...ciphers,
  webcrypto: crypto, subtle: crypto.subtle, randomUUID: () => crypto.randomUUID(), getRandomValues: (a) => crypto.getRandomValues(a),
  randomBytes: (n, cb) => { const b = buffer.Buffer.from(crypto.getRandomValues(new Uint8Array(n))); return cb ? queueMicrotask(() => cb(null, b)) : b; },
  randomInt: (a, b) => { const [lo, hi] = b === undefined ? [0, a] : [a, b]; return lo + Math.floor((crypto.getRandomValues(new Uint32Array(1))[0] / 2 ** 32) * (hi - lo)); },
  createHash: (n) => { if (String(n).toLowerCase() === "md5") { const m = (md5.md5 ?? md5).create(); return digest({ update: (d) => m.update(d), digest: () => m.array() }); } return digest(algorithm(n)()); },
  createHmac: (n, key) => digest(hashes.hmac(algorithm(n), [...buffer.Buffer.from(key)])),
  // Libraries look for these and use their own code if they are missing.
  generateKeyPairSync: undefined, generateKeyPair: undefined,
  timingSafeEqual: (a, b) => { if (a.length !== b.length) throw new RangeError("Input buffers must have the same byte length"); let d = 0; for (let i = 0; i < a.length; i++) d |= a[i] ^ b[i]; return d === 0; },
};

const EMPTY = ["net", "tls", "dns", "http2", "stream/promises", "stream/web", "worker_threads", "readline", "tty", "vm", "v8", "perf_hooks", "inspector", "punycode", "util/types", "cluster", "dgram", "repl"];

/** Outgoing requests, sent once the caller has finished writing. */
function httpClient(backend, protocol) {
  const { IncomingMessage } = httpModule(backend, protocol === "https");
  const request = (...args) => {
    const cb = args.find((x) => typeof x === "function"), given = args.find((x) => typeof x === "string" || x instanceof URL), o = args.find((x) => x && typeof x === "object" && !(x instanceof URL)) ?? {};
    const url = given ? String(given) : `${o.protocol ?? protocol + ":"}//${o.hostname ?? o.host ?? "localhost"}${o.port ? ":" + o.port : ""}${o.path ?? "/"}`;
    const headers = { ...o.headers }, body = [];
    const req = new stream.Writable({
      write(d, enc, done) { body.push(typeof d === "string" ? buffer.Buffer.from(d, enc) : d); done(); },
      final(done) {
        done();
        for (const k of Object.keys(headers)) if (/^(host|content-length|connection)$/i.test(k)) delete headers[k];
        backend.request({ url, method: o.method ?? "GET", headers, body: body.length ? buffer.Buffer.concat(body) : undefined }).then((r) => {
          if (req.destroyed) return;
          const res = new IncomingMessage({ method: null, url: "", httpVersion: "1.1", headers: Object.entries(r.headers) }, new Uint8Array(r.body));
          Object.assign(res, { statusCode: r.status, statusMessage: "" });
          req.emit("response", res);
        }, (e) => req.emit("error", e));
      },
    });
    if (cb) req.once("response", cb);
    return Object.assign(req, { setHeader: (k, v) => { headers[k] = v; }, getHeader: (k) => headers[k], removeHeader: (k) => { delete headers[k]; }, setTimeout: () => req, abort: () => req.destroy(), setNoDelay() {}, setSocketKeepAlive() {} });
  };
  return { request, get: (...args) => { const r = request(...args); r.end(); return r; } };
}

function make(name, backend) {
  const home = () => window.process.env.HOME ?? backend.basePath;
  const inVault = (p) => (p === backend.basePath || p.startsWith(`${backend.basePath}/`) ? p.slice(backend.basePath.length + 1) : `../${p}`);
  switch (name) {
    case "path": case "path/posix": return Object.assign(path, { posix: path, default: path, win32: { ...path, sep: "\\", delimiter: ";", isAbsolute: (p) => /^([a-z]:)?[\\/]/i.test(p) } });
    case "events": return Object.assign(EventEmitter, { EventEmitter, default: EventEmitter, setMaxListeners() {}, getMaxListeners: () => 10, getEventListeners: () => [], errorMonitor: Symbol("events.errorMonitor") });
    case "buffer": return { ...buffer, default: buffer };
    case "util": return { ...util, TextEncoder, TextDecoder, default: util };
    case "url": return { URL, URLSearchParams, parse: (u) => new URL(u), fileURLToPath: (u) => decodeURIComponent(new URL(u).pathname), pathToFileURL: (p) => new URL("file://" + encodeURI(p)), format: String };
    case "querystring": return { parse: (s) => Object.fromEntries(new URLSearchParams(s)), stringify: (o) => new URLSearchParams(o).toString() };
    case "console": return console;
    case "module": return { createRequire: () => (n) => window.require(n), builtinModules: EMPTY };
    case "crypto": return partly(name, cryptoModule);
    case "stream": return Object.assign(stream, { default: stream, EventEmitter });
    case "async_hooks": return { AsyncLocalStorage: class { #v; run(v, fn, ...a) { const old = this.#v; this.#v = v; try { return fn(...a); } finally { this.#v = old; } } getStore() { return this.#v; } enterWith(v) { this.#v = v; } exit(fn, ...a) { return this.run(undefined, fn, ...a); } }, AsyncResource: class { runInAsyncScope(fn, self, ...a) { return fn.apply(self, a); } } };
    case "diagnostics_channel": {
      // Nobody listens here.
      const channel = (name) => ({ name, hasSubscribers: false, publish() {}, subscribe() {}, unsubscribe: () => false, bindStore() {}, unbindStore: () => false, runStores: (_, fn, self, ...a) => fn.apply(self, a) });
      const run = (fn, _context, self, ...a) => fn.apply(self, a);
      const tracingChannel = (name) => ({ hasSubscribers: false, ...Object.fromEntries(["start", "end", "asyncStart", "asyncEnd", "error"].map((k) => [k, channel(`tracing:${name}:${k}`)])), subscribe() {}, unsubscribe: () => false, traceSync: run, tracePromise: async (...a) => run(...a), traceCallback: (fn, _at, _context, self, ...a) => fn.apply(self, a) });
      return { channel, tracingChannel, hasSubscribers: () => false, subscribe() {}, unsubscribe: () => false };
    }
    case "timers/promises": return { setTimeout: (ms, v) => sleep(ms).then(() => v), setImmediate: (v) => sleep(0).then(() => v) };
    case "fs": case "original-fs": return makeFs(backend);
    case "fs/promises": return nodeModule("fs", backend).promises;
    case "constants": return { ...FS_CONSTANTS, ...SIGNALS };
    case "http": case "https": return partly(name, { ...httpModule(backend, name === "https"), ...httpClient(backend, name), Agent: class {}, globalAgent: {} });
    case "child_process": return childProcess(backend);
    case "zlib": return Object.assign(zlib, { brotliDecompressSync: (d) => buffer.Buffer.from(brotliDecompress(buffer.Buffer.from(d))), brotliDecompress: (d, o, cb = o) => { try { cb(null, zlib.brotliDecompressSync(d)); } catch (e) { cb(e); } }, default: zlib });
    case "assert": case "assert/strict": return Object.assign(assert, { default: assert });
    case "timers": return { setTimeout, setInterval, clearTimeout, clearInterval, setImmediate: (fn, ...a) => setTimeout(fn, 0, ...a) };
    case "stream/consumers": {
      const all = async (s) => { const parts = []; for await (const p of s) parts.push(typeof p === "string" ? buffer.Buffer.from(p) : p); return buffer.Buffer.concat(parts); };
      const text = async (s) => (await all(s)).toString("utf8");
      return { buffer: all, text, json: async (s) => JSON.parse(await text(s)), arrayBuffer: async (s) => new Uint8Array(await all(s)).buffer, blob: async (s) => new Blob([await all(s)]) };
    }
    case "string_decoder": return { StringDecoder: class { #d = new TextDecoder(); write(b) { return this.#d.decode(b, { stream: true }); } end(b) { return b ? this.#d.decode(b) : ""; } } };
    case "os": return { platform: () => "linux", type: () => "Linux", arch: () => "x64", homedir: home,  tmpdir: () => "/tmp", hostname: () => "localhost", release: () => "", cpus: () => [], EOL: "\n", constants: { signals: SIGNALS, errno: {}, priority: {} }, networkInterfaces: () => ({}), loadavg: () => [0, 0, 0], uptime: () => 0, endianness: () => "LE", version: () => "", totalmem: () => 0, freemem: () => 0, userInfo: () => ({ username: window.process.env.USER ?? "user", homedir: home(), shell: window.process.env.SHELL ?? null, uid: 1000, gid: 1000 }) };
    case "process": return window.process;
    case "@electron/remote": return nodeModule("electron", backend).remote;
    case "electron": {
      const e = {
        shell: { openExternal: (u) => backend.openExternal(u), openPath: (p) => backend.openFile(inVault(p)).then(() => "", (e) => e.message), showItemInFolder: (p) => { backend.openFile(inVault(p).split("/").slice(0, -1).join("/")).catch(() => {}); } },
        clipboard: { writeText: (s) => navigator.clipboard.writeText(s), readText: () => "", write() {}, writeImage() {}, readImage: () => ({ isEmpty: () => true, toPNG: () => buffer.Buffer.alloc(0), toDataURL: () => "" }), readHTML: () => "", availableFormats: () => [], clear() {} },
        ipcRenderer: { on() {}, once() {}, send() {}, sendSync: () => null, invoke: async () => null, removeListener() {}, removeAllListeners() {} },
        webFrame: { setZoomLevel() {}, getZoomLevel: () => 0, getZoomFactor: () => 1, setZoomFactor() {} }, nativeImage: unavailable("electron.nativeImage"), webUtils: { getPathForFile: () => "" },
      };
      const win = Object.assign(new EventEmitter(), {
        id: 1, isMaximized: () => false, isMinimized: () => false, isFullScreen: () => false, isFocused: () => document.hasFocus(), isAlwaysOnTop: () => false, isDestroyed: () => false, isVisible: () => true,
        maximize() {}, unmaximize() {}, minimize() {}, restore() {}, focus() {}, show() {}, hide() {}, close() {}, setFullScreen() {}, setAlwaysOnTop() {}, setOpacity() {}, setTitle() {}, setSize() {}, setBounds() {},
        getBounds: () => ({ x: 0, y: 0, width: innerWidth, height: innerHeight }), getSize: () => [innerWidth, innerHeight], getOpacity: () => 1,
        webContents: Object.assign(new EventEmitter(), { id: 1, session: Object.assign(new EventEmitter(), { availableSpellCheckerLanguages: [] }), openDevTools() {}, getZoomFactor: () => 1, setZoomFactor() {}, send() {}, executeJavaScript: async () => null }),
      });
      const app = Object.assign(new EventEmitter(), { getVersion: () => apiVersion, getName: () => "vellum", getPath: () => backend.basePath, getAppPath: () => "/", getLocale: () => "en" });
      const dialog = { showMessageBox: async (_, o = _) => ({ response: (o.buttons?.length ?? 1) < 2 || confirm([o.message, o.detail].filter(Boolean).join("\n\n")) ? o.defaultId ?? 0 : o.cancelId ?? 1, checkboxChecked: false }), showErrorBox: (t, m) => alert(`${t}\n\n${m}`), showOpenDialog: async () => ({ canceled: true, filePaths: [] }), showSaveDialog: async () => ({ canceled: true }) };
      e.remote = new Proxy({ app, dialog, getCurrentWindow: () => win, getCurrentWebContents: () => win.webContents, BrowserWindow: { getAllWindows: () => [win], getFocusedWindow: () => win, fromId: () => win }, nativeTheme: Object.assign(new EventEmitter(), { shouldUseDarkColors: true, themeSource: "dark" }), shell: e.shell, clipboard: e.clipboard, safeStorage: { isEncryptionAvailable: () => false }, process: nodeModule("process", backend) }, { get: (o, k) => o[k] ?? (typeof k === "symbol" ? undefined : unavailable(`electron.remote.${k}`)) });
      return e;
    }
  }
  return EMPTY.includes(name) ? unavailable(name) : null;
}
