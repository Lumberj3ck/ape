/** A backend that keeps a vault in memory, for tests. */
export function memoryBackend(files) {
  const enc = new TextEncoder(), data = new Map(), folders = new Set(["/"]), now = Date.now();
  const parents = (p) => { for (let i = p.lastIndexOf("/"); i > 0; i = p.lastIndexOf("/", i - 1)) folders.add(p.slice(0, i)); };
  const put = (p, bytes) => { parents(p); data.set(p, { bytes, ctime: data.get(p)?.ctime ?? now, mtime: Date.now() }); };
  for (const [p, text] of Object.entries(files)) put(p, enc.encode(text).buffer);
  const failure = (code, p) => Object.assign(new Error(`${code}: ${p}`), { code });
  const stat = (p) => { const f = data.get(p); return f ? { type: "file", ctime: f.ctime, mtime: f.mtime, size: f.bytes.byteLength } : folders.has(p) ? { type: "folder", ctime: now, mtime: now, size: 0 } : null; };
  const hidden = (p) => p.split("/").some((x) => x.startsWith("."));
  const inside = (p) => [...data.keys(), ...folders].filter((x) => x.startsWith(p + "/"));
  const sync = {
    stat,
    list(p) { if (!folders.has(p)) throw failure("ENOENT", p); const pre = p === "/" ? "" : p + "/", direct = (x) => x !== "/" && x.startsWith(pre) && x !== p && !x.slice(pre.length).includes("/"); return { files: [...data.keys()].filter(direct), folders: [...folders].filter(direct) }; },
    read(p) { if (!data.has(p)) throw failure(folders.has(p) ? "EISDIR" : "ENOENT", p); return data.get(p).bytes.slice(0); },
    write(p, b) { put(p, b.slice(0)); },
    mkdir(p) { parents(p + "/x"); },
    chmod() {},
    remove(p, recursive) {
      if (data.delete(p)) return;
      if (!folders.has(p)) throw failure("ENOENT", p);
      if (inside(p).length && !recursive) throw failure("ENOTEMPTY", p);
      for (const x of [...inside(p), p]) { data.delete(x); folders.delete(x); }
    },
    rename(a, b, replace) {
      if (!stat(a)) throw failure("ENOENT", a);
      if (folders.has(b) || (data.has(b) && !replace)) throw failure("EEXIST", b);
      for (const k of [a, ...inside(a)]) {
        const to = b + k.slice(a.length);
        if (data.has(k)) { const v = data.get(k); data.delete(k); parents(to); data.set(to, v); } else if (folders.delete(k)) folders.add(to);
      }
    },
  };
  return {
    id: "memory", async saveSecrets(all) { this.secrets = all; },
    basePath: "/vault", files: data, sync,
    ...Object.fromEntries(Object.entries(sync).map(([name, fn]) => [name, async (...args) => fn(...args)])),
    async entries() { return [...[...folders].filter((p) => p !== "/" && !hidden(p)).map((path) => ({ path, folder: true })), ...[...data.keys()].filter((p) => !hidden(p)).map((path) => ({ path, folder: false, stat: stat(path) }))]; },
    async trash() { return false; },
    resourceUrl: (p) => "data:," + encodeURIComponent(p),
    async request({ url }) { throw new Error(`Network is off in tests: ${url}`); },
    opened: [],
    openExternal(url) { this.opened.push(url); },
    async openFile() {},
  };
}
