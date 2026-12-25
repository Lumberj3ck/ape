import { Events, normalizePath, parseYaml, stringifyYaml, getFrontMatterInfo, parseFrontMatterAliases } from "./base.js";
import { parseMetadata } from "./markdown.js";

export class TAbstractFile {
  parent = null;
  constructor(vault, path) { this.vault = vault; this.setPath(path); }
  setPath(path) { this.path = path; this.name = path.split("/").pop(); }
  getNewPathAfterRename(name) { return this.parent && !this.parent.isRoot() ? `${this.parent.path}/${name}` : name; }
}
export class TFile extends TAbstractFile {
  stat = { ctime: 0, mtime: 0, size: 0 };
  saving = false;
  setPath(path) {
    super.setPath(path);
    const dot = this.name.lastIndexOf(".");
    this.extension = dot > 0 ? this.name.slice(dot + 1).toLowerCase() : "";
    this.basename = dot > 0 ? this.name.slice(0, dot) : this.name;
  }
}
export class TFolder extends TAbstractFile {
  children = [];
  isRoot() { return this.path === "/"; }
  getParentPrefix() { return this.isRoot() ? "" : this.path + "/"; }
}
export class TExternalFile extends TFile {}

const decoder = new TextDecoder(), encoder = new TextEncoder();

/** File access through the backend, which is the only part that touches the disk. */
export class FileSystemAdapter {
  constructor(backend) { this.backend = backend; this.basePath = backend.basePath; }
  getName() { return this.basePath.split("/").filter(Boolean).pop() ?? "vault"; }
  getBasePath() { return this.basePath; }
  getFullPath(p) { return `${this.basePath}/${normalizePath(p)}`; }
  getFullRealPath(p) { return this.getFullPath(p); }
  getFilePath(p) { return "file://" + encodeURI(this.getFullPath(p)); }
  getResourcePath(p) { return this.backend.resourceUrl(normalizePath(p)); }
  async exists(p) { return (await this.stat(p)) != null; }
  stat(p) { return this.backend.stat(normalizePath(p)); }
  list(p) { return this.backend.list(normalizePath(p)); }
  async readBinary(p) { return this.backend.read(normalizePath(p)); }
  async read(p) { return decoder.decode(await this.readBinary(p)); }
  async writeBinary(p, data) { await this.backend.write(normalizePath(p), data); await this.vault?.reconcile(normalizePath(p)); }
  write(p, text) { return this.writeBinary(p, encoder.encode(text).buffer); }
  async append(p, text) { return this.write(p, ((await this.exists(p)) ? await this.read(p) : "") + text); }
  async appendBinary(p, data) {
    const old = (await this.exists(p)) ? new Uint8Array(await this.readBinary(p)) : new Uint8Array(), all = new Uint8Array(old.length + data.byteLength);
    all.set(old); all.set(new Uint8Array(data), old.length);
    return this.writeBinary(p, all.buffer);
  }
  async process(p, fn) { const old = await this.read(p), text = fn(old); if (text !== old) await this.write(p, text); return text; }
  async mkdir(p) { await this.backend.mkdir(normalizePath(p)); await this.vault?.reconcile(normalizePath(p)); }
  async remove(p) { await this.backend.remove(normalizePath(p), false); await this.vault?.reconcile(normalizePath(p)); }
  async rmdir(p, recursive) { await this.backend.remove(normalizePath(p), recursive); await this.vault?.reconcile(normalizePath(p)); }
  async rename(a, b) { await this.backend.rename(normalizePath(a), normalizePath(b)); }
  async copy(a, b) { return this.writeBinary(b, await this.readBinary(a)); }
  async trashLocal(p) {
    p = normalizePath(p);
    await this.backend.mkdir(".trash");
    const name = p.split("/").pop();
    let to = `.trash/${name}`;
    for (let n = 1; await this.exists(to); n++) to = `.trash/${n} ${name}`;
    await this.backend.rename(p, to);
    await this.vault?.reconcile(p);
  }
  async trashSystem(p) { const done = await this.backend.trash(normalizePath(p)); if (done) await this.vault?.reconcile(normalizePath(p)); return done; }
  static mkdir() { return Promise.reject(new Error("Not available: folders outside the vault")); }
  static readLocalFile() { return Promise.reject(new Error("Not available: files outside the vault")); }
}

export class Vault extends Events {
  fileMap = {};
  configDir = ".obsidian";
  config = {};
  #text = new Map();
  constructor(adapter) {
    super();
    this.adapter = adapter;
    adapter.vault = this;
    this.root = this.fileMap["/"] = new TFolder(this, "/");
    this.root.name = "";
  }
  /** `entries` is a flat list of `{ path, folder, stat }`. */
  loadEntries(entries) { for (const e of entries) this.#add(e.path, e.folder, e.stat); }
  #add(path, folder, stat) {
    const known = this.fileMap[path];
    if (known) return known;
    const file = new (folder ? TFolder : TFile)(this, path);
    if (stat && !folder) file.stat = { ctime: stat.ctime, mtime: stat.mtime, size: stat.size };
    const cut = path.lastIndexOf("/");
    file.parent = cut < 0 ? this.root : this.#add(path.slice(0, cut), true);
    file.parent.children.push(file);
    return (this.fileMap[path] = file);
  }
  /** Compares one path with the disk and raises the matching event. */
  async reconcile(path) {
    if (path.split("/").some((p) => p.startsWith("."))) return;
    const stat = await this.adapter.stat(path), known = this.fileMap[path];
    if (!stat) { if (known) this.#drop(known); return; }
    if (!known) { this.trigger("create", this.#add(path, stat.type === "folder", stat)); return; }
    if (known instanceof TFile) {
      known.stat = { ctime: stat.ctime, mtime: stat.mtime, size: stat.size };
      this.#text.delete(known);
      this.trigger("modify", known);
    }
  }
  #drop(file) {
    for (const c of [...(file.children ?? [])]) this.#drop(c);
    file.parent?.children.remove(file);
    delete this.fileMap[file.path];
    this.#text.delete(file);
    file.deleted = true;
    this.trigger("delete", file);
  }
  getName() { return this.adapter.getName(); }
  getRoot() { return this.root; }
  getAbstractFileByPath(p) { return this.fileMap[p === "" ? "/" : p] ?? null; }
  getAbstractFileByPathInsensitive(p) { const k = Object.keys(this.fileMap).find((x) => x.toLowerCase() === p.toLowerCase()); return k ? this.fileMap[k] : null; }
  getFileByPath(p) { const f = this.getAbstractFileByPath(p); return f instanceof TFile ? f : null; }
  getFolderByPath(p) { const f = this.getAbstractFileByPath(p); return f instanceof TFolder ? f : null; }
  getAllLoadedFiles() { return Object.values(this.fileMap); }
  getAllFolders(root) { return this.getAllLoadedFiles().filter((f) => f instanceof TFolder && (root || !f.isRoot())); }
  getFiles() { return this.getAllLoadedFiles().filter((f) => f instanceof TFile); }
  getMarkdownFiles() { return this.getFiles().filter((f) => f.extension === "md"); }
  getResourcePath(f) { return this.adapter.getResourcePath(f.path) + "?" + f.stat.mtime; }
  getAvailablePathForAttachments(name, extension, file) { return this.app.fileManager.getAvailablePathForAttachment(extension ? `${name}.${extension}` : name, file?.path ?? this.app.workspace.getActiveFile()?.path ?? ""); }
  getConfig(key) { return this.config[key] ?? { readableLineLength: true, strictLineBreaks: false, livePreview: true, useTab: true, tabSize: 4, useMarkdownLinks: false, newLinkFormat: "shortest", attachmentFolderPath: "/", showLineNumber: false, theme: "obsidian", baseFontSize: 16, mobileToolbarCommands: [], spellcheck: true, defaultViewMode: "source", foldHeading: true, foldIndent: true, vimMode: false, showInlineTitle: true, alwaysUpdateLinks: true, trashOption: "system", newFileLocation: "root", userIgnoreFilters: [] }[key]; }
  async readConfigJson(name) { const path = `${this.configDir}/${name}.json`; return (await this.adapter.exists(path)) ? JSON.parse(await this.adapter.read(path)) : null; }
  async writeConfigJson(name, data) { await this.adapter.write(`${this.configDir}/${name}.json`, JSON.stringify(data, null, 2)); }
  setConfig(key, v) { this.config[key] = v; this.trigger("config-changed", key); }
  exists(path) { return this.adapter.exists(path); }
  getAvailablePath(stem, ext) {
    const at = (n) => (n ? `${stem} ${n}` : stem) + (ext ? `.${ext}` : "");
    let n = 0;
    while (this.getAbstractFileByPathInsensitive(at(n))) n++;
    return at(n);
  }
  async create(path, data) { return this.createBinary(path, encoder.encode(data).buffer); }
  async createBinary(path, data) {
    path = normalizePath(path);
    if (await this.adapter.exists(path)) throw new Error("File already exists.");
    const folder = path.lastIndexOf("/");
    if (folder > 0 && !(await this.adapter.exists(path.slice(0, folder)))) throw new Error(`Folder does not exist: ${path.slice(0, folder)}`);
    await this.adapter.writeBinary(path, data);
    return this.fileMap[path] ?? Object.assign(new TFile(this, path), { stat: await this.adapter.stat(path) });
  }
  async createFolder(path) {
    path = normalizePath(path);
    if (await this.adapter.exists(path)) throw new Error("Folder already exists.");
    await this.adapter.mkdir(path);
    return this.fileMap[path];
  }
  async read(f) { const text = await this.adapter.read(f.path); this.#text.set(f, text); return text; }
  async cachedRead(f) { return this.#text.get(f) ?? this.read(f); }
  readBinary(f) { return this.adapter.readBinary(f.path); }
  async readRaw(p) { return this.adapter.read(p); }
  modify(f, text) { return this.adapter.write(f.path, text); }
  modifyBinary(f, data) { return this.adapter.writeBinary(f.path, data); }
  append(f, text) { return this.adapter.append(f.path, text); }
  appendBinary(f, data) { return this.adapter.appendBinary(f.path, data); }
  process(f, fn) { return this.adapter.process(f.path, fn); }
  delete(f, force) { return f instanceof TFolder ? this.adapter.rmdir(f.path, !!force) : this.adapter.remove(f.path); }
  async trash(f, system) { if (!(system && (await this.adapter.trashSystem(f.path)))) await this.adapter.trashLocal(f.path); }
  async rename(f, to) {
    to = normalizePath(to);
    if (await this.adapter.exists(to)) throw new Error("Destination file already exists!");
    await this.adapter.rename(f.path, to);
    const cut = to.lastIndexOf("/"), parent = cut < 0 ? this.root : this.#add(to.slice(0, cut), true), moved = [];
    f.parent.children.remove(f);
    f.parent = parent;
    parent.children.push(f);
    const move = (x, path) => {
      const old = x.path;
      delete this.fileMap[old];
      x.setPath(path);
      this.fileMap[path] = x;
      moved.push([x, old]);
      for (const c of x.children ?? []) move(c, `${path}/${c.name}`);
    };
    move(f, to);
    for (const [x, old] of moved) this.trigger("rename", x, old);
  }
  async copy(f, to) { await this.adapter.copy(f.path, to); return this.fileMap[normalizePath(to)]; }
  static recurseChildren(root, fn) {
    fn(root);
    for (const c of root.children ?? []) c instanceof TFolder ? Vault.recurseChildren(c, fn) : fn(c);
  }
}

export class MetadataCache extends Events {
  fileCache = {}; metadataCache = {}; resolvedLinks = {}; unresolvedLinks = {}; initialized = false;
  #byName = new Map();
  constructor(app, vault) {
    super();
    this.app = app; this.vault = vault;
    /* Everything here is up to date as soon as it is asked for. */
    this.onCleanCache = (fn) => { this.initialized ? fn() : this.on("resolved", function once() { app.metadataCache.off("resolved", once); fn(); }); };
    vault.on("create", (f) => { this.#byName.clear(); this.#update(f); });
    vault.on("modify", (f) => this.#update(f));
    vault.on("delete", (f) => {
      this.#byName.clear();
      const old = this.metadataCache[f.path] ?? null;
      for (const map of [this.metadataCache, this.resolvedLinks, this.unresolvedLinks]) delete map[f.path];
      if (f instanceof TFile) this.trigger("deleted", f, old);
    });
    vault.on("rename", (f, old) => {
      this.#byName.clear();
      for (const map of [this.metadataCache, this.resolvedLinks, this.unresolvedLinks]) if (old in map) { map[f.path] = map[old]; delete map[old]; }
    });
  }
  async indexAll() {
    await Promise.all(this.vault.getMarkdownFiles().map(async (f) => { this.metadataCache[f.path] = parseMetadata(await this.vault.cachedRead(f)); }));
    for (const f of this.vault.getMarkdownFiles()) this.resolveLinks(f);
    this.initialized = true;
    this.trigger("resolved");
  }
  async #update(f) {
    if (!(f instanceof TFile) || f.extension !== "md") return;
    let text;
    try { text = await this.vault.cachedRead(f); } catch { return; /* Deleted meanwhile. */ }
    const cache = (this.metadataCache[f.path] = await this.computeMetadataAsync(new TextEncoder().encode(text).buffer));
    this.trigger("changed", f, text, cache);
    this.resolveLinks(f);
    this.trigger("resolve", f);
    this.trigger("resolved");
  }
  // Plugins replace these to index other kinds of files.
  async computeMetadataAsync(data) { return parseMetadata(decoder.decode(data)); }
  async computeFileMetadataAsync(f) { this.metadataCache[f.path] = await this.computeMetadataAsync(await this.vault.readBinary(f)); }
  getLinkSuggestions() {
    return this.vault.getFiles().flatMap((file) => {
      const path = file.extension === "md" ? file.path.slice(0, -3) : file.path;
      return [{ file, path }, ...(parseFrontMatterAliases(this.getFileCache(file)?.frontmatter) ?? []).map((alias) => ({ file, path, alias }))];
    });
  }
  resolveLinks(f) {
    if (typeof f === "string") f = this.vault.getFileByPath(f);
    if (!f || !this.metadataCache[f.path]) return;
    const cache = this.metadataCache[f.path], yes = (this.resolvedLinks[f.path] = {}), no = (this.unresolvedLinks[f.path] = {});
    for (const { link } of [...(cache.links ?? []), ...(cache.embeds ?? []), ...(cache.frontmatterLinks ?? [])]) {
      const path = link.split("#")[0];
      if (!path) continue;
      const dest = this.getFirstLinkpathDest(path, f.path);
      dest ? (yes[dest.path] = (yes[dest.path] ?? 0) + 1) : (no[path] = (no[path] ?? 0) + 1);
    }
  }
  getCache(p) { return this.metadataCache[p] ?? null; }
  getFileCache(f) { return this.getCache(f.path); }
  getCachedFiles() { return Object.keys(this.metadataCache); }
  getFirstLinkpathDest(link, source) { return this.getLinkpathDest(link, source)[0] ?? null; }
  // The same order as `Index::resolve` in vellum-core.
  getLinkpathDest(link, source) {
    if (!link) { const f = this.vault.getFileByPath(source); return f ? [f] : []; }
    if (!this.#byName.size) for (const f of this.vault.getFiles()) {
      const key = (f.extension === "md" ? f.basename : f.name).toLowerCase();
      this.#byName.has(key) ? this.#byName.get(key).push(f) : this.#byName.set(key, [f]);
    }
    let target = link.replace(/^\/+/, "").toLowerCase();
    if (!this.#byName.has(target.split("/").pop())) target = target.replace(/\.md$/, "");
    const stem = (f) => (f.extension === "md" ? f.path.slice(0, -3) : f.path).toLowerCase();
    const folder = source.includes("/") ? source.slice(0, source.lastIndexOf("/") + 1).toLowerCase() : "";
    const relative = new URL(encodeURI(folder + target).replace(/[?#]/g, encodeURIComponent), "x://v/").pathname.slice(1);
    const rank = (f) => (stem(f) === target ? 0 : encodeURI(stem(f)) === relative ? 1 : 2);
    return (this.#byName.get(target.split("/").pop()) ?? [])
      .filter((f) => !target.includes("/") || ("/" + stem(f)).endsWith("/" + target) || rank(f) < 2)
      .sort((a, b) => rank(a) - rank(b) || a.path.split("/").length - b.path.split("/").length || a.path.length - b.path.length);
  }
  fileToLinktext(f, source, omitMd = true) {
    const name = omitMd && f.extension === "md" ? f.basename : f.name;
    if (this.getFirstLinkpathDest(name, "") === f) return name;
    return omitMd && f.extension === "md" ? f.path.slice(0, -3) : f.path;
  }
  getTags() {
    const count = {};
    for (const c of Object.values(this.metadataCache)) for (const { tag } of c.tags ?? []) count[tag] = (count[tag] ?? 0) + 1;
    return count;
  }
  getBacklinksForFile(f) {
    const data = new Map();
    for (const [path, links] of Object.entries(this.resolvedLinks)) if (links[f.path]) {
      data.set(path, this.metadataCache[path].links?.filter((l) => this.getFirstLinkpathDest(l.link.split("#")[0], path) === f) ?? []);
    }
    return { data, keys: () => [...data.keys()], get: (p) => data.get(p), count: () => data.size };
  }
  getAllPropertyInfos() {
    const infos = {};
    for (const c of Object.values(this.metadataCache)) for (const [name, v] of Object.entries(c.frontmatter ?? {})) {
      const type = Array.isArray(v) ? "multitext" : typeof v === "boolean" ? "checkbox" : typeof v === "number" ? "number" : "text";
      (infos[name.toLowerCase()] ??= { name, widget: type, type, occurrences: 0 }).occurrences++;
    }
    return infos;
  }
  getFrontmatterPropertyValuesForKey(key) { return Object.values(this.metadataCache).flatMap((c) => c.frontmatter?.[key] ?? []).map(String).unique(); }
  isUserIgnored() { return false; }
}

export class FileManager {
  constructor(app) { this.app = app; }
  getNewFileParent(source) { return this.app.vault.getAbstractFileByPath(source ?? "")?.parent ?? this.app.vault.getRoot(); }
  async createNewNote({ name = "Untitled", folder, content = "" } = {}) { return this.createNewMarkdownFile(folder ?? this.app.vault.getRoot(), name, content); }
  async createAndOpenMarkdownFile(path, newLeaf = false) {
    const stem = path.replace(/\.md$/, ""), at = stem.lastIndexOf("/");
    if (at > 0 && !this.app.vault.getAbstractFileByPath(stem.slice(0, at))) await this.app.vault.createFolder(stem.slice(0, at));
    const file = await this.app.vault.create(await this.#free(stem, "md"), "");
    await this.app.workspace.getLeaf(newLeaf).openFile(file);
    return file;
  }
  async createNewMarkdownFile(folder, name = "Untitled", content = "") { return this.app.vault.create(await this.#free(folder.getParentPrefix() + name.replace(/\.md$/, ""), "md"), content); }
  async #free(stem, ext) {
    let path = `${stem}.${ext}`;
    for (let n = 1; await this.app.vault.adapter.exists(path); n++) path = `${stem} ${n}.${ext}`;
    return path;
  }
  async getAvailablePathForAttachment(name, source) {
    const dot = name.lastIndexOf("."), config = this.app.vault.getConfig("attachmentFolderPath");
    const folder = config.startsWith("./") ? this.getNewFileParent(source).getParentPrefix() + config.slice(2) : config === "/" ? "" : config;
    if (folder && !(await this.app.vault.adapter.exists(folder))) await this.app.vault.createFolder(folder);
    return this.#free((folder ? folder.replace(/\/?$/, "/") : "") + (dot > 0 ? name.slice(0, dot) : name), dot > 0 ? name.slice(dot + 1) : "");
  }
  generateMarkdownLink(f, source, subpath = "", alias = "") {
    const embed = f.extension === "md" ? "" : "!";
    if (this.app.vault.getConfig("useMarkdownLinks")) return `${embed}[${alias || f.basename}](${encodeURI(f.path + subpath)})`;
    const text = this.app.metadataCache.fileToLinktext(f, source) + subpath;
    return `${embed}[[${text}${alias && alias !== text ? "|" + alias : ""}]]`;
  }
  /** Renames and updates every link that pointed at the file. */
  async renameFile(f, to) {
    const { vault, metadataCache: meta } = this.app, sources = [];
    const files = f instanceof TFolder ? vault.getFiles().filter((x) => x.path.startsWith(f.path + "/")) : [f];
    for (const path of Object.keys(meta.resolvedLinks)) {
      const cache = meta.getCache(path);
      for (const ref of [...(cache.links ?? []), ...(cache.embeds ?? [])]) {
        const target = ref.link.split("#")[0], dest = target && meta.getFirstLinkpathDest(target, path);
        if (dest && files.includes(dest)) sources.push({ source: vault.getFileByPath(path), ref, dest });
      }
    }
    await vault.rename(f, to);
    for (const [source, refs] of Map.groupBy(sources, (s) => s.source)) {
      await vault.process(source, (text) => {
        for (const { ref, dest } of refs.toSorted((a, b) => b.ref.position.start.offset - a.ref.position.start.offset)) {
          const { start, end } = ref.position;
          if (text.slice(start.offset, end.offset) !== ref.original) continue; // Edited since it was indexed.
          const old = ref.link.split("#")[0], next = old.includes("/") ? dest.path.replace(/\.md$/, "") : meta.fileToLinktext(dest, source.path);
          const wiki = ref.original.includes("[[");
          const changed = wiki ? ref.original.replace(old, () => next) : ref.original.replace(/\]\(.*\)$/s, () => `](${encodeURI(dest.path)}${ref.link.slice(old.length)})`);
          text = text.slice(0, start.offset) + changed + text.slice(end.offset);
        }
        return text;
      });
    }
  }
  async processFrontMatter(f, fn) {
    await this.app.vault.process(f, (text) => {
      const info = getFrontMatterInfo(text), data = (info.exists && parseYaml(info.frontmatter)) || {};
      fn(data);
      const body = text.slice(info.contentStart);
      return Object.keys(data).length ? `---\n${stringifyYaml(data)}---\n${body}` : body;
    });
  }
  async trashFile(f) { await this.app.vault.trash(f, true); return true; }
  async promptForDeletion(f) { if (!confirm(`Move “${f.name}” to the trash?`)) return false; return this.trashFile(f); }
  insertIntoFile(f, text) { return this.app.vault.append(f, `\n\n${text}`); }
}
