/** The backend provided by the `vellum-plugins` program. */
export async function nativeBackend(token) {
  const headers = { "X-Vellum-Token": token }, utf8 = new TextDecoder();
  const address = (operation, args) => `/rpc/${operation}?${Object.entries(args).filter(([, v]) => v !== undefined).map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join("&")}`;
  const failure = (text, path) => {
    let e = { code: "EIO", message: text };
    try { e = JSON.parse(text); } catch {}
    return Object.assign(new Error(`${e.code}: ${e.message}${path ? `, '${path}'` : ""}`), { code: e.code, path });
  };
  const call = async (operation, args = {}, body = null) => {
    const res = await fetch(address(operation, args), { method: "POST", headers, body });
    if (!res.ok) throw failure(await res.text(), args.path);
    return res.arrayBuffer();
  };
  /** Stops the page until the answer is there, as the `Sync` functions of Node.js do. */
  const callSync = (operation, args = {}, body = null) => {
    const x = new XMLHttpRequest();
    x.open("POST", address(operation, args), false);
    x.setRequestHeader("X-Vellum-Token", token);
    // The one way to get bytes from a request like this: every byte becomes one character.
    x.overrideMimeType("text/plain; charset=x-user-defined");
    x.send(body);
    const bytes = Uint8Array.from(x.responseText, (c) => c.charCodeAt(0) & 255);
    if (x.status !== 200) throw failure(utf8.decode(bytes), args.path);
    return bytes.buffer;
  };
  const json = (b) => JSON.parse(utf8.decode(b));
  const split = (buffer) => { const b = new Uint8Array(buffer), at = b.indexOf(10); return [json(b.subarray(0, at)), b.slice(at + 1)]; };
  const toBytes = async (body) => (body == null ? new Uint8Array() : new Uint8Array(await new Response(body).arrayBuffer()));
  /** A JSON line, then bytes. WebKit crashes when a custom address is sent a Blob, so it is never one. */
  const message = (head, body) => {
    const line = new TextEncoder().encode(JSON.stringify(head) + "\n"), all = new Uint8Array(line.length + (body?.length ?? 0));
    all.set(line);
    if (body) all.set(body, line.length);
    return all;
  };

  /** File operations over `call`, which gives a result or, with `fetch`, a promise. */
  const operations = (run, then, outside) => {
    const ask = (operation, args, body) => run(operation, { ...args, outside }, body);
    return {
      stat: (path) => then(ask("stat", { path }), json), list: (path) => then(ask("list", { path }), json), read: (path) => ask("read", { path }),
      write: (path, data) => then(ask("write", { path }, new Uint8Array(data)), () => {}), mkdir: (path) => then(ask("mkdir", { path }), () => {}),
      remove: (path, recursive) => then(ask("remove", { path, recursive: !!recursive }), () => {}),
      rename: (path, to, replace) => then(ask("rename", { path, to, replace: !!replace }), () => {}), chmod: (path, mode) => then(ask("chmod", { path, mode }), () => {}),
    };
  };
  const both = (outside) => ({ ...operations(call, (p, f) => p.then(f), outside), sync: operations(callSync, (v, f) => f(v), outside) });

  const info = json(await call("info"));
  if (info.env) Object.assign(window.process.env, info.env);
  const backend = {
    ...info, ...both(undefined),
    entries: () => call("entries").then(json), plugins: () => call("plugins").then(json), trash: (path) => call("trash", { path }).then(json),
    resourceUrl: (path) => `vellum://app/vault/${token}/${path.split("/").map(encodeURIComponent).join("/")}`,
    async request({ url, method, headers = {}, contentType, body }) {
      if (contentType) headers = { ...headers, "Content-Type": contentType };
      const [head, bytes] = split(await call("request", {}, message({ url, method, headers }, await toBytes(body))));
      return { ...head, body: bytes.buffer };
    },
    saveSecrets: (all) => call("secrets", {}, JSON.stringify(all)).then(() => {}),
    print: () => call("print").then(() => {}),
    openFile: (path) => call("open-file", { path }).then(() => {}),
    openExternal: (url) => call("open", { url }).then(() => {}),
    tell: (what, data = null) => call(what, {}, JSON.stringify(data)).then(() => {}),
    report: (data) => call("report", {}, JSON.stringify(data)),
  };
  if (!info.fullAccess) return backend;
  return Object.assign(backend, {
    outside: both(true),
    programs: {
      start: (spec) => call("program-start", {}, JSON.stringify(spec)).then(json),
      async read(id) {
        const [head, bytes] = split(await call("program-read", { id }));
        let at = 0;
        return { exit: head.exit, chunks: head.chunks.map(([n, size]) => [n, bytes.subarray(at, (at += size))]) };
      },
      write: (id, data, end) => call("program-write", { id, end: !!end }, data), kill: (id, signal) => call("program-kill", { id, signal }),
      run(spec, input) {
        const [head, bytes] = split(callSync("program-run", {}, message(spec, input)));
        return { ...head, stdout: bytes.subarray(0, head.stdout), stderr: bytes.subarray(head.stdout) };
      },
    },
    servers: {
      listen: (spec) => call("server-listen", {}, JSON.stringify(spec)).then(json),
      async next(id) { const b = await call("server-next", { id }); if (!b.byteLength) return null; const [head, body] = split(b); return { head, body }; },
      reply: (id, data, end) => call("server-reply", { id, end: !!end }, data), close: (id) => call("server-close", { id }),
    },
  });
}
