/** A backend that keeps a vault in memory, for tests. */
export function memoryBackend(files) {
  const enc = new TextEncoder(), data = new Map(), folders = new Set(["/"]), now = Date.now();
  const parents = (p) => { for (let i = p.lastIndexOf("/"); i > 0; i = p.lastIndexOf("/", i - 1)) folders.add(p.slice(0, i)); };
  const put = (p, bytes) => { parents(p); data.set(p, { bytes, ctime: data.get(p)?.ctime ?? now, mtime: Date.now() }); };
  for (const [p, text] of Object.entries(files)) put(p, enc.encode(text).buffer);
  const missing = (p) => Object.assign(new Error(`ENOENT: no such file or directory, '${p}'`), { code: "ENOENT" });
  const stat = (p) => { const f = data.get(p); return f ? { type: "file", ctime: f.ctime, mtime: f.mtime, size: f.bytes.byteLength } : folders.has(p) ? { type: "folder", ctime: now, mtime: now, size: 0 } : null; };
  const hidden = (p) => p.split("/").some((x) => x.startsWith("."));
  return {
    basePath: "/vault", files: data,
    async entries() { return [...[...folders].filter((p) => p !== "/" && !hidden(p)).map((path) => ({ path, folder: true })), ...[...data.keys()].filter((p) => !hidden(p)).map((path) => ({ path, folder: false, stat: stat(path) }))]; },
    async stat(p) { return stat(p); },
    async list(p) { const pre = p === "/" ? "" : p + "/", direct = (x) => x !== "/" && x.startsWith(pre) && x !== p && !x.slice(pre.length).includes("/"); return { files: [...data.keys()].filter(direct), folders: [...folders].filter(direct) }; },
    async read(p) { if (!data.has(p)) throw missing(p); return data.get(p).bytes.slice(0); },
    async write(p, b) { put(p, b.slice(0)); },
    async mkdir(p) { parents(p + "/x"); },
    async remove(p, recursive) { if (data.delete(p)) return; if (!folders.has(p)) throw missing(p); const inside = [...data.keys(), ...folders].filter((x) => x.startsWith(p + "/")); if (inside.length && !recursive) throw new Error("ENOTEMPTY"); for (const x of [...inside, p]) { data.delete(x); folders.delete(x); } },
    async rename(a, b) { if (!data.has(a) && !folders.has(a)) throw missing(a); for (const k of [...data.keys()]) if (k === a || k.startsWith(a + "/")) { const v = data.get(k); data.delete(k); parents(b + k.slice(a.length)); data.set(b + k.slice(a.length), v); } for (const k of [...folders]) if (k === a || k.startsWith(a + "/")) { folders.delete(k); folders.add(b + k.slice(a.length)); } },
    async trash() { return false; },
    resourceUrl: (p) => "data:," + encodeURIComponent(p),
    async request({ url }) { throw new Error(`Network is off in tests: ${url}`); },
    openExternal() {},
  };
}
