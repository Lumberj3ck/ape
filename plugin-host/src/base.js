import moment from "moment";
import * as YAML from "yaml";

export { moment };
export const apiVersion = "1.16.0";

export class Events {
  #handlers = new Map();
  on(name, fn, ctx) {
    const ref = { e: this, name, fn, ctx };
    if (!this.#handlers.has(name)) this.#handlers.set(name, []);
    this.#handlers.get(name).push(ref);
    return ref;
  }
  off(name, fn) { this.#filter(name, (r) => r.fn !== fn); }
  offref(ref) { if (ref) this.#filter(ref.name, (r) => r !== ref); }
  #filter(name, keep) {
    const list = this.#handlers.get(name);
    if (list) this.#handlers.set(name, list.filter(keep));
  }
  trigger(name, ...args) { for (const ref of [...(this.#handlers.get(name) ?? [])]) this.tryTrigger(ref, args); }
  // One plugin's failing listener must not stop the others.
  tryTrigger(ref, args) { try { ref.fn.apply(ref.ctx, args); } catch (e) { reportError(e); } }
}

export class Component {
  _loaded = false;
  _children = [];
  _cleanup = [];
  load() {
    if (this._loaded) return;
    this._loaded = true;
    const result = this.onload();
    for (const c of [...this._children]) c.load();
    return result;
  }
  onload() {}
  unload() {
    if (!this._loaded) return;
    this._loaded = false;
    for (const c of this._children.splice(0).reverse()) c.unload();
    for (const fn of this._cleanup.splice(0).reverse()) try { fn(); } catch (e) { reportError(e); }
    this.onunload();
  }
  onunload() {}
  addChild(c) { this._children.push(c); if (this._loaded) c.load(); return c; }
  removeChild(c) { this._children.remove(c); c.unload(); return c; }
  register(fn) { this._cleanup.push(fn); }
  registerEvent(ref) { this.register(() => ref?.e?.offref(ref)); }
  registerDomEvent(el, type, fn, options) {
    el.addEventListener(type, fn, options);
    this.register(() => el.removeEventListener(type, fn, options));
  }
  registerInterval(id) { this.register(() => clearInterval(id)); return id; }
  registerScopeEvent(handler) { this.register(() => handler.scope.unregister(handler)); }
}

const mac = /Mac/.test(navigator.platform);
export const Platform = {
  isDesktop: true, isMobile: false, isDesktopApp: true, isMobileApp: false, isIosApp: false, isAndroidApp: false,
  isPhone: false, isTablet: false, isMacOS: mac, isWin: /Win/.test(navigator.platform), isLinux: /Linux/.test(navigator.platform),
  isSafari: false, resourcePathPrefix: "vellum://vault/",
};

const pressed = (e, mod) => ({
  Mod: mac ? e.metaKey : e.ctrlKey, Ctrl: e.ctrlKey, Meta: e.metaKey, Shift: e.shiftKey, Alt: e.altKey,
})[mod] ?? false;

export class Scope {
  constructor(parent) { this.parent = parent; this.keys = []; }
  register(modifiers, key, func) {
    const handler = { scope: this, modifiers, key, func };
    this.keys.push(handler);
    return handler;
  }
  unregister(handler) { this.keys.remove(handler); }
  handleKey(e) {
    for (const h of [...this.keys]) {
      if (h.key != null && h.key.toLowerCase() !== e.key?.toLowerCase()) continue;
      if (h.modifiers) {
        const want = new Set(h.modifiers.map((m) => (m === "Mod" ? (mac ? "Meta" : "Ctrl") : m)));
        if (["Ctrl", "Meta", "Shift", "Alt"].some((m) => want.has(m) !== pressed(e, m))) continue;
      }
      const result = h.func(e, { modifiers: null, key: e.key, vkey: e.key });
      if (result === false) { e.preventDefault(); e.stopPropagation(); }
      if (result !== undefined) return result;
    }
    return this.parent?.handleKey(e);
  }
}

export class Keymap {
  #scopes = [];
  constructor(root) {
    this.#scopes.push(root);
    window.addEventListener("keydown", (e) => { if (!e.isComposing) this.#scopes.at(-1).handleKey(e); }, true);
  }
  pushScope(scope) { this.popScope(scope); this.#scopes.push(scope); }
  popScope(scope) { this.#scopes.remove(scope); }
  getRootScope() { return this.#scopes[0]; }
  static isModifier(e, mod) { return pressed(e, mod); }
  static isModEvent(e) {
    if (!e) return false;
    if (e.button === 1) return "tab";
    if (!pressed(e, "Mod")) return false;
    return e.altKey ? (e.shiftKey ? "window" : "split") : "tab";
  }
}

export function debounce(fn, wait = 0, resetTimer = false) {
  let timer = null, args, self, due = 0;
  const run = () => {
    const left = due - Date.now();
    if (left > 0) { timer = setTimeout(run, left); return; }
    timer = null;
    return fn.apply(self, args);
  };
  const debounced = function (...a) {
    args = a; self = this;
    if (timer == null) { due = Date.now() + wait; timer = setTimeout(run, wait); }
    else if (resetTimer) due = Date.now() + wait;
    return debounced;
  };
  debounced.cancel = () => { clearTimeout(timer); timer = null; return debounced; };
  debounced.run = () => { if (timer != null) { clearTimeout(timer); timer = null; due = 0; return fn.apply(self, args); } };
  return debounced;
}

export const requireApiVersion = (v) => apiVersion.localeCompare(v, "en", { numeric: true }) >= 0;
export const getLanguage = () => "en";
export const normalizePath = (p) => String(p).replace(/[\\/]+/g, "/").replace(/^\/+|\/+$/g, "").replace(/[\u00a0\u202f]/g, " ").normalize("NFC") || "/";

export const parseYaml = (s) => YAML.parse(s, { uniqueKeys: false, logLevel: "silent" });
export const stringifyYaml = (v) => YAML.stringify(v, { lineWidth: 0 });

export const parseLinktext = (text) => {
  const i = text.indexOf("#");
  return i < 0 ? { path: text, subpath: "" } : { path: text.slice(0, i), subpath: text.slice(i) };
};
export const getLinkpath = (text) => parseLinktext(text).path;
export const stripHeading = (h) => h.replace(/[!"#$%&()*+,.:;<=>?@^`{|}~/[\]\\]/g, " ").replace(/\s+/g, " ").trim();
export const stripHeadingForLink = (h) => h.replace(/[#|^\\]|%%|\[\[|\]\]/g, " ").replace(/\s+/g, " ").trim();

export function getFrontMatterInfo(content) {
  const m = /^---[ \t]*\r?\n([\s\S]*?)(?:^|\r?\n)---[ \t]*(?:\r?\n|$)/m.exec(content);
  if (!m || m.index !== 0) return { exists: false, frontmatter: "", from: 0, to: 0, contentStart: 0 };
  const from = content.indexOf("\n") + 1;
  return { exists: true, frontmatter: m[1], from, to: from + m[1].length, contentStart: m[0].length };
}
export const parseFrontMatterEntry = (fm, key) => {
  if (!fm) return null;
  const found = Object.keys(fm).find((k) => (key instanceof RegExp ? key.test(k) : k === key));
  return found === undefined ? null : fm[found];
};
export const parseFrontMatterStringArray = (fm, key) => {
  const v = parseFrontMatterEntry(fm, key);
  if (v == null) return null;
  return (Array.isArray(v) ? v : String(v).split(",")).filter((x) => x != null).map((x) => String(x).trim()).filter(Boolean);
};
export const parseFrontMatterAliases = (fm) => parseFrontMatterStringArray(fm, /^alias(es)?$/i);
export const parseFrontMatterTags = (fm) => {
  const tags = parseFrontMatterStringArray(fm, /^tags?$/i)?.flatMap((t) => t.split(/\s+/));
  return tags?.map((t) => (t.startsWith("#") ? t : "#" + t)) ?? null;
};
export const parsePropertyId = (id) => { const i = id.indexOf("."); return { type: id.slice(0, i), name: id.slice(i + 1) }; };

export const arrayBufferToBase64 = (b) => {
  const bytes = new Uint8Array(b);
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
};
export const base64ToArrayBuffer = (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0)).buffer;
export const arrayBufferToHex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");
export const hexToArrayBuffer = (s) => Uint8Array.from(s.match(/../g) ?? [], (x) => parseInt(x, 16)).buffer;
export const getBlobArrayBuffer = (blob) => blob.arrayBuffer();

/** Every word must occur; scores fall with distance and gaps, as higher is better. */
export function prepareSimpleSearch(query) {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return (text) => {
    const lower = text.toLowerCase(), matches = [];
    let score = 0;
    for (const w of words) {
      const i = lower.indexOf(w);
      if (i < 0) return null;
      for (let j = i; j >= 0; j = lower.indexOf(w, j + w.length)) matches.push([j, j + w.length]);
      score -= i / 100;
    }
    return { score, matches: matches.sort((a, b) => a[0] - b[0]) };
  };
}
export function prepareFuzzySearch(query) {
  const simple = prepareSimpleSearch(query), chars = [...query.toLowerCase().replace(/\s+/g, "")];
  return (text) => {
    if (!chars.length) return { score: 0, matches: [] };
    const exact = simple(text);
    if (exact) return exact;
    const lower = text.toLowerCase(), matches = [];
    let at = 0, score = -1;
    for (const c of chars) {
      const i = lower.indexOf(c, at);
      if (i < 0) return null;
      if (matches.length && matches.at(-1)[1] === i) matches.at(-1)[1] = i + c.length;
      else { matches.push([i, i + c.length]); score -= 0.2 + (i - at) / 100; }
      at = i + c.length;
    }
    return { score, matches };
  };
}
export const prepareQuery = (query) => ({ query, tokens: query.toLowerCase().split(/\s+/), fuzzy: [...query.toLowerCase()] });
export const fuzzySearch = (q, text) => prepareFuzzySearch(q.query)(text);
export const sortSearchResults = (r) => r.sort((a, b) => b.match.score - a.match.score);
export function renderMatches(el, text, matches, offset = 0) {
  let at = 0;
  for (const [from, to] of matches ?? []) {
    const a = Math.max(from + offset, at), b = Math.min(to + offset, text.length);
    if (b <= a) continue;
    el.appendText(text.slice(at, a));
    el.createSpan({ cls: "suggestion-highlight", text: text.slice(a, b) });
    at = b;
  }
  el.appendText(text.slice(at));
}
export const renderResults = (el, text, result, offset) => renderMatches(el, text, result?.matches ?? null, offset);
