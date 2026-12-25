// The parts of Node.js and Electron that make sense in a page. Anything that would
// run programs or reach outside the vault fails with a clear error when called.

import path from "path-browserify";
import EventEmitter from "events";
import * as buffer from "buffer";
import util from "util";
import hashes from "hash.js";
import md5 from "js-md5";
import stream from "stream-browserify";
import { apiVersion } from "./base.js";

const unavailable = (module) => new Proxy(function () {}, {
  get: (target, key) => (key === "bind" ? () => unavailable(module) : key === "prototype" ? target.prototype : typeof key === "symbol" || key === "then" || key === "__esModule" ? undefined : key === "default" ? unavailable(module) : unavailable(`${module}.${String(key)}`)),
  apply: () => { throw new Error(`Not available to plugins: ${module}`); },
  construct: () => { throw new Error(`Not available to plugins: ${module}`); },
});

function memo(fn) { let v; return (...args) => (v ??= fn(...args)); }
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
const FS_CONSTANTS = { F_OK: 0, X_OK: 1, W_OK: 2, R_OK: 4, O_RDONLY: 0, O_WRONLY: 1, O_RDWR: 2, O_CREAT: 64, O_EXCL: 128, O_TRUNC: 512, O_APPEND: 1024, S_IFMT: 61440, S_IFREG: 32768, S_IFDIR: 16384, S_IFLNK: 40960, COPYFILE_EXCL: 1 };
const FS_NAMES = "access appendFile chmod chown close copyFile cp createReadStream createWriteStream exists fstat fsync ftruncate futimes lchown link lstat lutimes mkdir mkdtemp open opendir read readdir readFile readlink readv realpath rename rm rmdir stat statfs symlink truncate unlink unwatchFile utimes watch watchFile write writeFile writev".split(" ");
/** Node's `fs` for absolute paths inside the vault. The page cannot wait for the disk, so the
 *  `Sync` functions do not work. */
const vaultFs = memo((backend) => {
  const fail = (code, p) => Object.assign(new Error(`${code}: ${code === "ENOENT" ? "no such file or directory" : "plugins can only reach files in the vault"}, '${p}'`), { code, path: p });
  const at = (p) => {
    const full = path.normalize(p instanceof URL ? decodeURIComponent(p.pathname) : String(p)), base = path.normalize(backend.basePath);
    if (full !== base && !full.startsWith(base + "/")) throw fail("EACCES", p);
    return full.slice(base.length + 1) || "/";
  };
  const bytes = (d, enc) => { const b = typeof d === "string" ? buffer.Buffer.from(d, enc) : d; return b instanceof ArrayBuffer ? b : b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); };
  const encoding = (o) => (typeof o === "string" ? o : o?.encoding);
  const stat = async (p) => {
    const s = await backend.stat(at(p));
    if (!s) throw fail("ENOENT", p);
    const is = (t) => () => s.type === t;
    return { size: s.size, mtimeMs: s.mtime, ctimeMs: s.ctime, birthtimeMs: s.ctime, mtime: new Date(s.mtime), ctime: new Date(s.ctime), birthtime: new Date(s.ctime), mode: 0o644, isFile: is("file"), isDirectory: is("folder"), isSymbolicLink: () => false };
  };
  const readFile = async (p, o) => { await stat(p); const b = buffer.Buffer.from(await backend.read(at(p))); return encoding(o) ? b.toString(encoding(o)) : b; };
  const writeFile = async (p, d, o) => { await backend.write(at(p), bytes(d, encoding(o))); };
  const remove = async (p, o) => { if (o?.force && !(await backend.stat(at(p)))) return; await stat(p); await backend.remove(at(p), !!o?.recursive); };
  const promises = {
    stat, lstat: stat, readFile, writeFile, rm: remove, unlink: remove, rmdir: remove, access: async (p) => { await stat(p); },
    appendFile: async (p, d, o) => writeFile(p, buffer.Buffer.concat([(await backend.stat(at(p))) ? await readFile(p) : buffer.Buffer.alloc(0), buffer.Buffer.from(bytes(d, encoding(o)))])),
    copyFile: async (a, b) => writeFile(b, await readFile(a)), rename: async (a, b) => { await backend.rename(at(a), at(b)); }, mkdir: async (p) => { await backend.mkdir(at(p)); }, realpath: async (p) => { at(p); return p; },
    readdir: async (p, o) => {
      const { files, folders } = await backend.list(at(p)), entry = (folder) => (f) => { const name = f.split("/").pop(); return o?.withFileTypes ? { name, isFile: () => !folder, isDirectory: () => folder, isSymbolicLink: () => false } : name; };
      return [...folders.map(entry(true)), ...files.map(entry(false))];
    },
  };
  const missing = (n) => unavailable(`fs.${n}`), fs = { constants: FS_CONSTANTS, ...FS_CONSTANTS, existsSync: () => false, Stats: class {}, ReadStream: class {}, WriteStream: class {} };
  for (const n of FS_NAMES) {
    fs[n + "Sync"] ??= missing(n + "Sync");
    // Bundlers copy a module's own properties, so every function has to be one.
    fs[n] = promises[n] ? (...args) => { const cb = args.pop(); promises[n](...args).then((v) => cb(null, v), (e) => cb(e)); } : missing(n);
    promises[n] ??= async () => { throw new Error(`Not available to plugins: fs.promises.${n}`); };
  }
  fs.exists = (p, cb) => promises.access(p).then(() => cb(true), () => cb(false));
  fs.realpath.native = fs.realpath;
  Object.assign(promises, { constants: FS_CONSTANTS, default: promises });
  return Object.assign(fs, { promises, default: fs });
});

const digest = (h) => {
  const out = { update(d, enc) { h.update(typeof d === "string" ? [...buffer.Buffer.from(d, enc)] : [...new Uint8Array(d.buffer ?? d, d.byteOffset, d.byteLength)]); return out; }, digest(enc) { const b = buffer.Buffer.from(h.digest()); return enc ? b.toString(enc) : b; } };
  return out;
};
const algorithm = (n) => { const h = hashes[String(n).toLowerCase().replace("-", "")]; if (!h) throw new Error(`Unsupported hash: ${n}`); return h; };
const cryptoModule = {
  webcrypto: crypto, subtle: crypto.subtle, randomUUID: () => crypto.randomUUID(), getRandomValues: (a) => crypto.getRandomValues(a),
  randomBytes: (n, cb) => { const b = buffer.Buffer.from(crypto.getRandomValues(new Uint8Array(n))); return cb ? queueMicrotask(() => cb(null, b)) : b; },
  randomInt: (a, b) => { const [lo, hi] = b === undefined ? [0, a] : [a, b]; return lo + Math.floor((crypto.getRandomValues(new Uint32Array(1))[0] / 2 ** 32) * (hi - lo)); },
  createHash: (n) => { if (String(n).toLowerCase() === "md5") { const m = (md5.md5 ?? md5).create(); return digest({ update: (d) => m.update(d), digest: () => m.array() }); } return digest(algorithm(n)()); },
  createHmac: (n, key) => digest(hashes.hmac(algorithm(n), [...buffer.Buffer.from(key)])),
  timingSafeEqual: (a, b) => { if (a.length !== b.length) throw new RangeError("Input buffers must have the same byte length"); let d = 0; for (let i = 0; i < a.length; i++) d |= a[i] ^ b[i]; return d === 0; },
};
const SIGNALS = { SIGHUP: 1, SIGINT: 2, SIGQUIT: 3, SIGABRT: 6, SIGKILL: 9, SIGUSR1: 10, SIGUSR2: 12, SIGPIPE: 13, SIGALRM: 14, SIGTERM: 15, SIGCHLD: 17, SIGCONT: 18, SIGSTOP: 19 };

const EMPTY = ["child_process", "net", "tls", "dns", "http2", "zlib", "stream/promises", "stream/web", "assert", "worker_threads", "readline", "tty", "vm", "v8", "perf_hooks", "diagnostics_channel", "inspector", "punycode", "util/types", "cluster", "dgram", "repl"];

function make(name, backend) {
  switch (name) {
    case "path": case "path/posix": return Object.assign(path, { posix: path, default: path });
    case "events": return Object.assign(EventEmitter, { EventEmitter, default: EventEmitter, setMaxListeners() {}, getMaxListeners: () => 10, getEventListeners: () => [], errorMonitor: Symbol("events.errorMonitor") });
    case "buffer": return { ...buffer, default: buffer };
    case "util": return { ...util, TextEncoder, TextDecoder, default: util };
    case "url": return { URL, URLSearchParams, parse: (u) => new URL(u), fileURLToPath: (u) => decodeURIComponent(new URL(u).pathname), pathToFileURL: (p) => new URL("file://" + encodeURI(p)), format: String };
    case "querystring": return { parse: (s) => Object.fromEntries(new URLSearchParams(s)), stringify: (o) => new URLSearchParams(o).toString() };
    case "console": return console;
    case "module": return { createRequire: () => (n) => window.require(n), builtinModules: EMPTY };
    case "crypto": return partly(name, cryptoModule);
    case "stream": return Object.assign(stream, { default: stream });
    case "async_hooks": return { AsyncLocalStorage: class { #v; run(v, fn, ...a) { const old = this.#v; this.#v = v; try { return fn(...a); } finally { this.#v = old; } } getStore() { return this.#v; } enterWith(v) { this.#v = v; } exit(fn, ...a) { return this.run(undefined, fn, ...a); } }, AsyncResource: class { runInAsyncScope(fn, self, ...a) { return fn.apply(self, a); } } };
    case "timers/promises": return { setTimeout: (ms, v) => sleep(ms).then(() => v), setImmediate: (v) => sleep(0).then(() => v) };
    case "fs": case "original-fs": return vaultFs(backend);
    case "fs/promises": return vaultFs(backend).promises;
    case "constants": return { ...FS_CONSTANTS, ...SIGNALS };
    case "http": case "https": return partly(name, { METHODS: ["DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT"], STATUS_CODES: { 200: "OK", 201: "Created", 204: "No Content", 400: "Bad Request", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found", 500: "Internal Server Error" }, Agent: class {}, IncomingMessage: class extends EventEmitter {}, ServerResponse: class extends EventEmitter {}, globalAgent: {} });
    case "timers": return { setTimeout, setInterval, clearTimeout, clearInterval, setImmediate: (fn, ...a) => setTimeout(fn, 0, ...a) };
    case "string_decoder": return { StringDecoder: class { #d = new TextDecoder(); write(b) { return this.#d.decode(b, { stream: true }); } end(b) { return b ? this.#d.decode(b) : ""; } } };
    case "os": return { platform: () => "linux", type: () => "Linux", arch: () => "x64", homedir: () => backend.basePath, tmpdir: () => "/tmp", hostname: () => "localhost", release: () => "", cpus: () => [], EOL: "\n", constants: { signals: SIGNALS, errno: {}, priority: {} }, networkInterfaces: () => ({}), loadavg: () => [0, 0, 0], uptime: () => 0, endianness: () => "LE", version: () => "", totalmem: () => 0, freemem: () => 0, userInfo: () => ({ username: "user", homedir: backend.basePath }) };
    case "process": return window.process;
    case "@electron/remote": return nodeModule("electron", backend).remote;
    case "electron": {
      const e = {
        shell: { openExternal: (u) => backend.openExternal(u), openPath: unavailable("electron.shell.openPath"), showItemInFolder() {} },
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
