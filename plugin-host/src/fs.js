// Node's `fs` for plugins: the vault, or the whole disk if the user allowed that.
import path from "path-browserify";
import { Buffer } from "buffer";
import { Readable, Writable } from "stream-browserify";

export const FS_CONSTANTS = { F_OK: 0, X_OK: 1, W_OK: 2, R_OK: 4, O_RDONLY: 0, O_WRONLY: 1, O_RDWR: 2, O_CREAT: 64, O_EXCL: 128, O_TRUNC: 512, O_APPEND: 1024, S_IFMT: 61440, S_IFREG: 32768, S_IFDIR: 16384, S_IFLNK: 40960, COPYFILE_EXCL: 1 };
const REASONS = { ENOENT: "no such file or directory", EACCES: "plugins can only reach files in the vault", EEXIST: "file already exists", EBADF: "bad file descriptor", EISDIR: "illegal operation on a directory", ENOTEMPTY: "directory not empty" };
const failure = (code, call, p) => Object.assign(new Error(`${code}: ${REASONS[code]}, ${call} '${p}'`), { code, syscall: call, path: String(p) });
const encodingOf = (o) => { const e = typeof o === "string" ? o : o?.encoding; return e === "buffer" ? null : e; };
const toBuffer = (d, enc) => (typeof d === "string" ? Buffer.from(d, enc) : Buffer.from(d.buffer ?? d, d.byteOffset ?? 0, d.byteLength));
const exact = (b) => b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength);

class Stats {
  constructor(s) {
    const folder = s.type === "folder";
    Object.assign(this, { size: s.size, mode: s.mode ?? (folder ? 0o40755 : 0o100644), mtimeMs: s.mtime, atimeMs: s.mtime, ctimeMs: s.ctime, birthtimeMs: s.ctime, mtime: new Date(s.mtime), atime: new Date(s.mtime), ctime: new Date(s.ctime), birthtime: new Date(s.ctime), dev: 0, ino: 0, nlink: 1, uid: 1000, gid: 1000 });
    Object.defineProperty(this, "folder", { value: folder });
  }
  isFile() { return !this.folder; }
  isDirectory() { return this.folder; }
  isSymbolicLink() { return false; }
  isFIFO() { return false; }
  isSocket() { return false; }
  isBlockDevice() { return false; }
  isCharacterDevice() { return false; }
}

export function makeFs(backend) {
  const base = path.normalize(backend.basePath), files = new Map();
  let nextFd = 3;
  /** The backend's own path for a file name, or an error if it may not be used. */
  const at = (p, call = "open") => {
    const full = path.resolve(base, p instanceof URL ? decodeURIComponent(p.pathname) : String(p));
    if (backend.fullAccess) return full;
    if (full !== base && !full.startsWith(base + "/")) throw failure("EACCES", call, p);
    return full.slice(base.length + 1) || "/";
  };
  const store = backend.fullAccess ? backend.outside : backend;

  // Each function is written once, yielding its requests. They then run either with
  // `await` or, for the `Sync` form, with requests that block.
  const ops = {
    *stat(p, o) {
      const s = yield ["stat", at(p, "stat")];
      if (!s && o?.throwIfNoEntry === false) return undefined;
      if (!s) throw failure("ENOENT", "stat", p);
      return new Stats(s);
    },
    *lstat(p, o) { return yield* ops.stat(p, o); },
    *access(p) { yield* ops.stat(p); },
    *readFile(p, o) {
      const enc = encodingOf(o), b = files.has(p) ? files.get(p).data : Buffer.from(yield ["read", at(p)]);
      return enc ? b.toString(enc) : b;
    },
    *writeFile(p, d, o) {
      if (o?.flag?.startsWith("a")) return yield* ops.appendFile(p, d, encodingOf(o));
      if (o?.flag?.includes("x") && (yield ["stat", at(p)])) throw failure("EEXIST", "open", p);
      yield ["write", at(p), exact(toBuffer(d, encodingOf(o)))];
      if (o?.mode != null) yield ["chmod", at(p), Number(o.mode)];
    },
    *appendFile(p, d, o) {
      const old = (yield ["stat", at(p)]) ? Buffer.from(yield ["read", at(p)]) : Buffer.alloc(0);
      yield ["write", at(p), exact(Buffer.concat([old, toBuffer(d, encodingOf(o))]))];
    },
    *copyFile(a, b, flags) {
      if (flags & FS_CONSTANTS.COPYFILE_EXCL && (yield ["stat", at(b)])) throw failure("EEXIST", "copyfile", b);
      yield ["write", at(b), yield ["read", at(a)]];
    },
    // Vaults may lie on a disk without hard links, and what callers want is a complete new file.
    *link(a, b) { yield* ops.copyFile(a, b, FS_CONSTANTS.COPYFILE_EXCL); },
    *cp(a, b, o) {
      const s = yield* ops.stat(a);
      if (!s.isDirectory()) return yield* ops.copyFile(a, b);
      if (!o?.recursive) throw failure("EISDIR", "cp", a);
      yield ["mkdir", at(b)];
      for (const name of yield* ops.readdir(a)) yield* ops.cp(path.join(a, name), path.join(b, name), o);
    },
    *rename(a, b) { yield ["rename", at(a, "rename"), at(b, "rename"), true]; },
    *mkdir(p, o) {
      if (!o?.recursive) {
        if (yield ["stat", at(p, "mkdir")]) throw failure("EEXIST", "mkdir", p);
        yield* ops.stat(path.dirname(path.resolve(base, String(p))));
      }
      yield ["mkdir", at(p, "mkdir")];
    },
    *mkdtemp(prefix) {
      const p = prefix + crypto.randomUUID().slice(0, 6);
      yield ["mkdir", at(p, "mkdtemp")];
      return p;
    },
    *rm(p, o) {
      const s = yield ["stat", at(p, "rm")];
      if (!s && o?.force) return;
      if (!s) throw failure("ENOENT", "rm", p);
      if (s.type === "folder" && !o?.recursive) throw failure("EISDIR", "rm", p);
      yield ["remove", at(p), !!o?.recursive];
    },
    *unlink(p) { if ((yield* ops.stat(p)).isDirectory()) throw failure("EISDIR", "unlink", p); yield ["remove", at(p), false]; },
    *rmdir(p, o) { yield* ops.stat(p); yield ["remove", at(p), !!o?.recursive]; },
    *readdir(p, o) {
      const out = [];
      const walk = function* (dir, prefix) {
        const { files: f, folders } = yield ["list", at(dir, "scandir")];
        for (const [list, folder] of [[folders, true], [f, false]]) {
          for (const x of list) {
            const name = x.split("/").pop();
            out.push(o?.withFileTypes ? Object.assign(new Stats({ type: folder ? "folder" : "file", mtime: 0, ctime: 0, size: 0 }), { name, parentPath: String(dir), path: String(dir) }) : prefix + name);
            if (folder && o?.recursive) yield* walk(path.join(dir, name), prefix + name + "/");
          }
        }
      };
      yield* walk(String(p), "");
      return out;
    },
    // Without full access, a path outside the vault is given back as it came, which tells nothing.
    *realpath(p) { const full = path.resolve(base, String(p)); if (backend.fullAccess || full.startsWith(base)) yield* ops.stat(p); return full; },
    *chmod(p, mode) { yield ["chmod", at(p, "chmod"), typeof mode === "string" ? parseInt(mode, 8) : mode]; },
    *truncate(p, n = 0) { const b = Buffer.from(yield ["read", at(p)]); yield ["write", at(p), exact(Buffer.concat([b.subarray(0, n), Buffer.alloc(Math.max(0, n - b.length))]))]; },
    *utimes(p) { yield* ops.stat(p); },
    // Open files are kept in memory and written when they are closed.
    *open(p, flags = "r") {
      if (typeof flags === "number") flags = flags & 3 ? (flags & FS_CONSTANTS.O_APPEND ? "a" : flags & FS_CONSTANTS.O_TRUNC ? "w" : "r+") + (flags & FS_CONSTANTS.O_EXCL ? "x" : "") : "r";
      const s = yield ["stat", at(p)], folder = s?.type === "folder";
      // A folder can be opened to look at it or to flush it.
      if (folder && !flags.startsWith("r")) throw failure("EISDIR", "open", p);
      if (s && flags.includes("x")) throw failure("EEXIST", "open", p);
      if (!s && flags.startsWith("r")) throw failure("ENOENT", "open", p);
      const data = s && !folder && !flags.startsWith("w") ? Buffer.from(yield ["read", at(p)]) : Buffer.alloc(0);
      const file = { path: p, data, position: 0, append: flags.startsWith("a"), dirty: false };
      if (!s || flags.startsWith("w")) yield ["write", at(p), exact(data)];
      files.set(nextFd, file);
      return nextFd++;
    },
    *close(fd) { yield* ops.fsync(fd); files.delete(fd); },
    *fsync(fd) { const f = opened(fd, "fsync"); if (f.dirty) { f.dirty = false; yield ["write", at(f.path), exact(f.data)]; } },
    *fstat(fd) { const f = opened(fd, "fstat"), s = yield* ops.stat(f.path); s.size = f.data.length; return s; },
    *read(fd, target, offset = 0, length = target.byteLength - offset, position = null) {
      if (offset && typeof offset === "object") ({ offset = 0, length = target.byteLength - offset, position = null } = offset);
      const f = opened(fd, "read"), from = position ?? f.position, part = f.data.subarray(from, from + length);
      new Uint8Array(target.buffer, target.byteOffset, target.byteLength).set(part, offset);
      if (position == null) f.position += part.length;
      return part.length;
    },
    *write(fd, data, offset, length, position) {
      const f = opened(fd, "write"), text = typeof data === "string";
      const bytes = text ? Buffer.from(data, length) : toBuffer(data).subarray(offset ?? 0, (offset ?? 0) + (length ?? data.byteLength));
      const wanted = text ? offset : position, to = f.append ? f.data.length : wanted ?? f.position;
      if (f.data.length < to + bytes.length) f.data = Buffer.concat([f.data, Buffer.alloc(to + bytes.length - f.data.length)]);
      f.data.set(bytes, to);
      f.dirty = true;
      if (wanted == null) f.position = to + bytes.length;
      return bytes.length;
    },
  };
  const opened = (fd, call) => { const f = files.get(fd); if (!f) throw failure("EBADF", call, fd); return f; };

  const now = (name) => (...args) => {
    const steps = ops[name](...args);
    let r = steps.next();
    while (!r.done) {
      let v, failed = null;
      try { v = store.sync[r.value[0]](...r.value.slice(1)); } catch (e) { failed = e; }
      r = failed ? steps.throw(failed) : steps.next(v);
    }
    return r.value;
  };
  const later = (name) => async (...args) => {
    const steps = ops[name](...args);
    let r = steps.next();
    while (!r.done) {
      let v, failed = null;
      try { v = await store[r.value[0]](...r.value.slice(1)); } catch (e) { failed = e; }
      r = failed ? steps.throw(failed) : steps.next(v);
    }
    return r.value;
  };

  // Bundlers copy a module's own properties, so every function has to be one.
  const fs = { constants: FS_CONSTANTS, ...FS_CONSTANTS, Stats }, promises = { constants: FS_CONSTANTS };
  for (const name of Object.keys(ops)) {
    promises[name] = later(name);
    fs[name + "Sync"] = now(name);
    fs[name] = (...args) => { const cb = args.pop(); promises[name](...args).then((v) => cb(null, v), (e) => cb(e)); };
  }
  for (const name of ["chown", "fchmod", "futimes", "lchown", "lutimes", "opendir", "readlink", "readv", "statfs", "symlink", "unwatchFile", "watch", "watchFile", "writev", "ftruncate"]) {
    const missing = () => { throw new Error(`Not available to plugins: fs.${name}`); };
    fs[name] = fs[name + "Sync"] = missing;
    promises[name] = async () => missing();
  }
  promises.open = async (p, flags) => {
    const fd = await later("open")(p, flags);
    return {
      fd, close: () => promises.close(fd), stat: () => promises.fstat(fd), sync: () => promises.fsync(fd), readFile: (o) => promises.readFile(fd, o),
      read: async (b, ...r) => ({ bytesRead: await promises.read(fd, b, ...r), buffer: b }), write: async (d, ...r) => ({ bytesWritten: await promises.write(fd, d, ...r), buffer: d }),
      writeFile: async (d, o) => { opened(fd, "write").data = toBuffer(d, encodingOf(o)); files.get(fd).dirty = true; }, appendFile: (d) => promises.write(fd, d, opened(fd, "write").data.length),
    };
  };
  fs.existsSync = (p) => { try { return !!store.sync.stat(at(p)); } catch { return false; } };
  fs.exists = (p, cb) => promises.access(p).then(() => cb(true), () => cb(false));
  fs.realpath.native = fs.realpath;
  fs.realpathSync.native = fs.realpathSync;

  class ReadStream extends Readable {
    constructor(p, o) {
      super(o);
      this.path = p;
      const { start = 0, end = Infinity } = typeof o === "object" ? o ?? {} : {};
      if (encodingOf(o)) this.setEncoding(encodingOf(o));
      this.source = promises.readFile(p).then((b) => { this.emit("open"); this.emit("ready"); return b.subarray(start, end + 1); });
      this.source.catch(() => {});
      this.offset = 0;
    }
    _read(n) {
      this.source.then((b) => { const part = b.subarray(this.offset, this.offset + Math.max(n, 65536)); this.offset += part.length; this.push(part.length ? part : null); }, (e) => this.destroy(e));
    }
    close(cb) { this.destroy(); cb?.(); }
  }
  class WriteStream extends Writable {
    constructor(p, o) {
      super();
      this.path = p; this.bytesWritten = 0;
      this.opened = promises.open(p, o?.flags ?? "w");
      this.opened.then((h) => { this.emit("open", h.fd); this.emit("ready"); }, (e) => this.destroy(e));
    }
    _write(chunk, enc, cb) { this.opened.then((h) => h.write(toBuffer(chunk, enc))).then((r) => { this.bytesWritten += r.bytesWritten; cb(); }, cb); }
    _final(cb) { this.opened.then((h) => h.close()).then(() => cb(), cb); }
    close(cb) { this.end(cb); }
  }
  Object.assign(fs, { ReadStream, WriteStream, createReadStream: (p, o) => new ReadStream(p, o), createWriteStream: (p, o) => new WriteStream(p, o) });
  promises.default = promises;
  return Object.assign(fs, { promises, default: fs });
}
