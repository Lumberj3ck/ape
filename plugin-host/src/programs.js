// Node's `child_process`, `http` and `https` servers. They need full access; without it,
// everything fails the way Node reports a missing permission.
import { Buffer } from "buffer";
import { Readable, Writable } from "stream-browserify";
import EventEmitter from "events";
import util from "util";

export const SIGNALS = { SIGHUP: 1, SIGINT: 2, SIGQUIT: 3, SIGABRT: 6, SIGKILL: 9, SIGUSR1: 10, SIGUSR2: 12, SIGPIPE: 13, SIGALRM: 14, SIGTERM: 15, SIGCHLD: 17, SIGCONT: 18, SIGSTOP: 19 };
const signalName = (n) => Object.keys(SIGNALS).find((k) => SIGNALS[k] === n) ?? null;
const later = (fn) => setTimeout(fn, 0);
const asBuffer = (d, enc) => (typeof d === "string" ? Buffer.from(d, enc) : Buffer.from(d));

export function childProcess(backend) {
  const denied = () => Object.assign(new Error("plugins may not run programs until you turn on full access for this vault"), { code: "EACCES" });
  const describe = (e, file, args) => Object.assign(new Error(`spawn ${file} ${e.code ?? "EIO"}${e.code === "ENOENT" ? "" : `: ${e.message}`}`), { code: e.code ?? "EIO", errno: -1, syscall: `spawn ${file}`, path: file, spawnargs: args });
  const quote = (s) => (/^[\w@%+=:,./-]+$/.test(s) ? s : `'${s.replaceAll("'", `'\\''`)}'`);
  const specify = (file, args, o) => {
    const env = Object.fromEntries(Object.entries(o.env ?? window.process.env).filter(([, v]) => v !== undefined).map(([k, v]) => [k, String(v)]));
    const cwd = o.cwd instanceof URL ? decodeURIComponent(o.cwd.pathname) : o.cwd;
    // Node also joins the arguments unquoted when it uses a shell.
    return { file: o.shell ? [file, ...args].join(" ") : String(file), args: args.map(String), shell: !!o.shell, cwd: cwd ?? undefined, env, timeout: o.timeout || undefined };
  };

  class ChildProcess extends EventEmitter {
    pid = undefined; exitCode = null; signalCode = null; killed = false; connected = false;
    #id = null;
    constructor(file, args, o) {
      super();
      this.spawnfile = file; this.spawnargs = [file, ...args];
      const stdio = Array.isArray(o.stdio) ? o.stdio : [o.stdio, o.stdio, o.stdio], piped = (i) => !["ignore", "inherit"].includes(stdio[i]);
      const output = () => new Readable({ read() {} });
      this.stdout = piped(1) ? output() : null;
      this.stderr = piped(2) ? output() : null;
      let id;
      const started = new Promise((yes) => { id = yes; });
      const send = (data, end) => started.then((n) => backend.programs.write(n, data, end));
      this.stdin = piped(0) ? new Writable({ write: (d, enc, cb) => { send(asBuffer(d, enc), false).then(() => cb(), cb); }, final: (cb) => { send(null, true).then(() => cb(), () => cb()); } }) : null;
      this.stdio = [this.stdin, this.stdout, this.stderr];
      // As in Node, writing to a program that has ended must not crash the caller by itself.
      this.stdin?.on("error", () => {});
      const start = backend.programs ? backend.programs.start(specify(file, args, o)) : Promise.reject(denied());
      start.then(async (r) => {
        this.#id = r.id; this.pid = r.pid;
        id(r.id);
        if (!this.stdin) send(null, true).catch(() => {});
        if (this.killed) this.kill(this.killed);
        this.emit("spawn");
        for (;;) {
          const { chunks, exit } = await backend.programs.read(r.id);
          for (const [n, data] of chunks) (n === 1 ? this.stdout : this.stderr)?.push(Buffer.from(data));
          if (exit) return this.#end(exit.code, signalName(exit.signal));
        }
      }).catch((e) => { this.stdout?.push(null); this.stderr?.push(null); this.emit("error", describe(e, file, args)); });
      if (o.timeout) { const t = setTimeout(() => { this.timedOut = true; this.kill(o.killSignal); }, o.timeout); this.once("exit", () => clearTimeout(t)); }
      o.signal?.addEventListener("abort", () => { if (this.kill(o.killSignal)) this.emit("error", Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" })); });
    }
    #end(code, signal) {
      this.#id = null;
      this.exitCode = code; this.signalCode = signal;
      this.emit("exit", code, signal);
      // `close` comes once everything the program wrote has been read.
      const open = [this.stdout, this.stderr].filter((s) => s);
      let left = open.length;
      const done = () => { if (--left <= 0) this.emit("close", code, signal); };
      for (const s of open) { s.once("end", done); s.push(null); if (s.readableFlowing === null && !s.listenerCount("readable")) s.resume(); }
      if (!left) later(done);
    }
    kill(signal = "SIGTERM") {
      if (this.exitCode !== null || this.signalCode !== null) return false;
      this.killed = signal;
      if (this.#id !== null) backend.programs.kill(this.#id, typeof signal === "number" ? signal : SIGNALS[signal] ?? 15).catch(() => {});
      return true;
    }
    ref() {}
    unref() {}
    disconnect() {}
  }

  const sort = (args, o) => (Array.isArray(args) ? [args, o ?? {}] : [[], args ?? o ?? {}]);
  const spawn = (file, a, b) => { const [args, o] = sort(a, b); return new ChildProcess(file, args, o); };
  const execFile = (file, ...rest) => {
    const cb = rest.findLast((x) => typeof x === "function"), [args, o] = sort(...rest.filter((x) => typeof x !== "function"));
    const child = spawn(file, args, o), out = [[], []], enc = o.encoding === undefined ? "utf8" : o.encoding;
    child.stdout?.on("data", (d) => out[0].push(d));
    child.stderr?.on("data", (d) => out[1].push(d));
    const text = (i) => { const b = Buffer.concat(out[i]); return !enc || enc === "buffer" ? b : b.toString(enc); };
    let failed = false;
    child.on("error", (e) => { failed = true; cb?.(e, text(0), text(1)); });
    child.on("close", (code, signal) => {
      if (failed) return;
      const cmd = [file, ...args].join(" ");
      cb?.(code === 0 ? null : Object.assign(new Error(`Command failed: ${cmd}\n${text(1)}`), { code, killed: !!child.killed, signal, cmd, stdout: text(0), stderr: text(1) }), text(0), text(1));
    });
    return child;
  };
  const exec = (command, ...rest) => { const o = rest.find((x) => x && typeof x === "object") ?? {}; return execFile(command, { ...o, shell: o.shell ?? true }, ...rest.filter((x) => typeof x === "function")); };
  for (const fn of [exec, execFile]) fn[util.promisify.custom] = (...args) => { let child; const p = new Promise((yes, no) => { child = fn(...args, (e, stdout, stderr) => (e ? no(Object.assign(e, { stdout, stderr })) : yes({ stdout, stderr }))); }); return Object.assign(p, { child }); };

  const spawnSync = (file, a, b) => {
    const [args, o] = sort(a, b), convert = (d) => { const x = Buffer.from(d); return o.encoding && o.encoding !== "buffer" ? x.toString(o.encoding) : x; };
    try {
      if (!backend.programs) throw denied();
      const r = backend.programs.run(specify(file, args, o), o.input == null ? null : asBuffer(o.input)), stdout = convert(r.stdout), stderr = convert(r.stderr);
      const error = r.timedOut ? Object.assign(new Error(`spawnSync ${file} ETIMEDOUT`), { code: "ETIMEDOUT" }) : undefined;
      return { pid: 0, status: r.code, signal: signalName(r.signal), stdout, stderr, output: [null, stdout, stderr], error };
    } catch (e) {
      return { pid: 0, status: null, signal: null, stdout: null, stderr: null, output: null, error: describe(e, file, args) };
    }
  };
  const execFileSync = (file, a, b) => {
    const r = spawnSync(file, a, b);
    if (r.error) throw Object.assign(r.error, r, { error: undefined });
    if (r.status !== 0) throw Object.assign(new Error(`Command failed: ${file}\n${r.stderr}`), r);
    return r.stdout;
  };
  const module = { ChildProcess, spawn, exec, execFile, spawnSync, execFileSync, execSync: (command, o) => execFileSync(command, [], { ...o, shell: true }), fork: () => { throw new Error("Not available to plugins: child_process.fork"); }, quote };
  return Object.assign(module, { default: module });
}

const STATUS_CODES = { 200: "OK", 201: "Created", 202: "Accepted", 204: "No Content", 206: "Partial Content", 301: "Moved Permanently", 302: "Found", 304: "Not Modified", 307: "Temporary Redirect", 400: "Bad Request", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 406: "Not Acceptable", 409: "Conflict", 411: "Length Required", 413: "Payload Too Large", 415: "Unsupported Media Type", 422: "Unprocessable Entity", 429: "Too Many Requests", 500: "Internal Server Error", 501: "Not Implemented", 503: "Service Unavailable" };

export function httpModule(backend, secure) {
  class IncomingMessage extends Readable {
    constructor(head, body) {
      super({ read() {} });
      this.method = head.method; this.url = head.url; this.httpVersion = head.httpVersion;
      [this.httpVersionMajor, this.httpVersionMinor] = head.httpVersion.split(".").map(Number);
      this.headers = {}; this.rawHeaders = head.headers.flat(); this.complete = true; this.aborted = false; this.trailers = {};
      for (const [k, v] of head.headers) { const key = k.toLowerCase(); this.headers[key] = key in this.headers && key !== "host" ? `${this.headers[key]}${key === "cookie" ? "; " : ", "}${v}` : v; }
      this.socket = this.connection = Object.assign(new EventEmitter(), { remoteAddress: head.remoteAddress, remotePort: head.remotePort, localAddress: "127.0.0.1", encrypted: secure, readable: true, writable: true, destroyed: false, destroy() {}, setTimeout() {}, setKeepAlive() {}, setNoDelay() {}, end() {}, ref() {}, unref() {} });
      if (body.length) this.push(Buffer.from(body));
      this.push(null);
    }
    setTimeout() { return this; }
  }
  /** Sends its head with the first write. The connection closes at the end, so no length is needed. */
  class ServerResponse extends Writable {
    statusCode = 200; statusMessage = undefined; sendDate = true; _header = null; finished = false; chunkedEncoding = false; shouldKeepAlive = false;
    #headers = new Map();
    constructor(req, id) { super(); this.req = req; this.id = id; this.socket = this.connection = req.socket; this.on("finish", () => { this.finished = true; this.socket.writable = false; }); }
    get headersSent() { return this._header !== null; }
    setHeader(k, v) { if (this.headersSent) throw Object.assign(new Error("Cannot set headers after they are sent to the client"), { code: "ERR_HTTP_HEADERS_SENT" }); this.#headers.set(k.toLowerCase(), [k, v]); return this; }
    appendHeader(k, v) { const old = this.getHeader(k); return this.setHeader(k, old === undefined ? v : [old, v].flat()); }
    getHeader(k) { return this.#headers.get(k.toLowerCase())?.[1]; }
    getHeaders() { return Object.fromEntries([...this.#headers].map(([k, [, v]]) => [k, v])); }
    getHeaderNames() { return [...this.#headers.keys()]; }
    hasHeader(k) { return this.#headers.has(k.toLowerCase()); }
    removeHeader(k) { this.#headers.delete(k.toLowerCase()); }
    writeHead(status, message, headers) {
      if (typeof message === "object") [message, headers] = [undefined, message];
      this.statusCode = status; this.statusMessage = message ?? this.statusMessage;
      for (const [k, v] of Array.isArray(headers) ? headers : Object.entries(headers ?? {})) this.setHeader(k, v);
      this._implicitHeader();
      return this;
    }
    _implicitHeader() {
      if (this.headersSent) return;
      const clean = (s) => String(s).replace(/[\r\n]/g, "");
      this.removeHeader("connection"); this.removeHeader("transfer-encoding");
      const lines = [...this.#headers.values()].flatMap(([k, v]) => [v].flat().map((x) => `${clean(k)}: ${clean(x)}`));
      if (this.sendDate && !this.hasHeader("date")) lines.push(`Date: ${new Date().toUTCString()}`);
      this._header = [`HTTP/1.1 ${this.statusCode} ${clean(this.statusMessage ?? STATUS_CODES[this.statusCode] ?? "")}`, ...lines, "Connection: close", "", ""].join("\r\n");
      this.pending = Buffer.from(this._header);
    }
    flushHeaders() { this._implicitHeader(); this.#send(null, false).catch(() => {}); }
    #send(data, end) {
      this._implicitHeader();
      const body = data && this.req.method !== "HEAD" ? data : Buffer.alloc(0), all = this.pending ? Buffer.concat([this.pending, body]) : body;
      this.pending = null;
      return backend.servers.reply(this.id, all, end);
    }
    _write(d, enc, cb) { this.#send(asBuffer(d, enc), false).then(() => cb(), () => { this.socket.emit("close"); cb(); }); }
    _final(cb) { this.#send(null, true).then(() => cb(), () => cb()); }
    writeContinue() {}
    setTimeout() { return this; }
    assignSocket() {}
  }
  class Server extends EventEmitter {
    listening = false; keepAliveTimeout = 5000; headersTimeout = 60000; requestTimeout = 300000; timeout = 0; maxConnections = 0;
    #info = null;
    constructor(options, handler) { super(); if (typeof options === "function") [options, handler] = [{}, options]; this.options = options ?? {}; if (handler) this.on("request", handler); }
    listen(...args) {
      const cb = args.findLast((x) => typeof x === "function"), o = args[0] && typeof args[0] === "object" ? args[0] : { port: args[0], host: typeof args[1] === "string" ? args[1] : undefined };
      if (cb) this.once("listening", cb);
      const { key, cert } = this.options, pem = (x) => (x == null ? undefined : [x].flat().map(String).join("\n"));
      const start = backend.servers ? backend.servers.listen({ port: Number(o.port ?? 0), host: o.host, ...(secure ? { key: pem(key), cert: pem(cert) } : {}) }) : Promise.reject(Object.assign(new Error("listen EACCES: plugins may not open servers until you turn on full access for this vault"), { code: "EACCES" }));
      start.then(async (info) => {
        this.#info = info; this.listening = true;
        if (this.closing) return this.#stop();
        this.emit("listening");
        for (let r; (r = await backend.servers.next(info.id)); ) {
          const req = new IncomingMessage(r.head, r.body), res = new ServerResponse(req, r.head.id);
          try { this.emit("request", req, res); } catch (e) { reportError(e); if (!res.headersSent) res.writeHead(500); res.end(); }
        }
      }).catch((e) => { if (this.listenerCount("error")) this.emit("error", Object.assign(e, { syscall: "listen", port: o.port })); else console.error(e); });
      return this;
    }
    #stop() { const { id } = this.#info; this.#info = null; this.listening = false; return backend.servers.close(id).then(() => this.emit("close")); }
    close(cb) { if (cb) this.once("close", () => cb()); if (this.#info) this.#stop(); else { this.closing = true; later(() => this.emit("close")); } return this; }
    address() { return this.#info && { address: this.#info.address, port: this.#info.port, family: this.#info.address.includes(":") ? "IPv6" : "IPv4" }; }
    closeAllConnections() {}
    closeIdleConnections() {}
    setTimeout() { return this; }
    ref() { return this; }
    unref() { return this; }
  }
  return { METHODS: ["DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT"], STATUS_CODES, IncomingMessage, ServerResponse, Server, createServer: (o, handler) => new Server(o, handler), maxHeaderSize: 16384 };
}
