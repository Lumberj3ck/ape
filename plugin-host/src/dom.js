// The helper methods the plugin API adds to built-in prototypes and `window`.

const define = (target, methods) => {
  for (const [name, value] of Object.entries(methods)) {
    if (!Object.hasOwn(target, name)) Object.defineProperty(target, name, { value, writable: true, configurable: true });
  }
};

const isNode = (v) => v != null && typeof v === "object" && typeof v.nodeType === "number";

function fill(el, options, callback) {
  const o = typeof options === "string" ? { cls: options } : (options ?? {});
  if (o.cls) el.addClasses([o.cls].flat().flatMap((c) => String(c).split(/\s+/)));
  if (o.text != null) el.setText(o.text);
  if (o.attr) el.setAttrs(o.attr);
  for (const key of ["title", "value", "type", "placeholder", "href"]) {
    if (o[key] == null) continue;
    if (key === "value" || key === "type" || key === "placeholder") el[key] = o[key];
    else el.setAttribute(key, o[key]);
  }
  if (o.parent) o.prepend ? o.parent.insertBefore(el, o.parent.firstChild) : o.parent.appendChild(el);
  callback?.(el);
  return el;
}

const createEl = (tag, options, callback) => fill(document.createElement(tag), options, callback);
const createSvg = (tag, options, callback) => fill(document.createElementNS("http://www.w3.org/2000/svg", tag), options, callback);
const within = (parent, options) => ({ ...(typeof options === "string" ? { cls: options } : options), parent });

const delegated = new WeakMap();

export function install() {
  define(Object, {
    isEmpty: (o) => Object.keys(o).length === 0,
    each: (o, fn, ctx) => Object.entries(o).every(([k, v]) => fn.call(ctx, v, k) !== false),
  });
  define(Array, { combine: (arrays) => arrays.flat(1) });
  define(Array.prototype, {
    first() { return this[0]; },
    last() { return this[this.length - 1]; },
    contains(v) { return this.includes(v); },
    remove(v) { for (let i = this.length - 1; i >= 0; i--) if (this[i] === v) this.splice(i, 1); },
    shuffle() {
      for (let i = this.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        [this[i], this[j]] = [this[j], this[i]];
      }
      return this;
    },
    unique() { return [...new Set(this)]; },
  });
  define(Math, { clamp: (v, lo, hi) => Math.min(Math.max(v, lo), hi), square: (v) => v * v });
  define(String, { isString: (v) => typeof v === "string" });
  define(Number, { isNumber: (v) => typeof v === "number" });
  define(String.prototype, {
    contains(v) { return this.includes(v); },
    format(...args) { return this.replace(/\{(\d+)\}/g, (all, i) => args[i] ?? all); },
  });
  define(Node.prototype, {
    detach() { this.parentNode?.removeChild(this); },
    empty() { while (this.lastChild) this.removeChild(this.lastChild); },
    insertAfter(node, child) { return this.insertBefore(node, child ? child.nextSibling : this.firstChild); },
    indexOf(child) { return Array.prototype.indexOf.call(this.childNodes, child); },
    setChildrenInPlace(children) { this.replaceChildren(...children); },
    appendText(text) { this.appendChild(document.createTextNode(text)); },
    instanceOf(type) { return this instanceof type || this instanceof (this.ownerDocument?.defaultView?.[type.name] ?? type); },
    createEl(tag, o, cb) { return createEl(tag, within(this, o), cb); },
    createDiv(o, cb) { return createEl("div", within(this, o), cb); },
    createSpan(o, cb) { return createEl("span", within(this, o), cb); },
    createSvg(tag, o, cb) { return createSvg(tag, within(this, o), cb); },
  });
  Object.defineProperties(Node.prototype, {
    doc: { configurable: true, get() { return this.ownerDocument ?? this; } },
    win: { configurable: true, get() { return this.doc.defaultView ?? window; } },
    constructorWin: { configurable: true, get() { return window; } },
  });
  const find = {
    find(s) { return this.querySelector(s); },
    findAll(s) { return [...this.querySelectorAll(s)]; },
  };
  define(DocumentFragment.prototype, find);
  define(Element.prototype, {
    ...find,
    findAllSelf(s) { return [...(this.matches(s) ? [this] : []), ...this.querySelectorAll(s)]; },
    getText() { return this.textContent ?? ""; },
    setText(v) { isNode(v) ? this.replaceChildren(v) : (this.textContent = v); },
    addClass(...c) { this.addClasses(c); },
    addClasses(c) { this.classList.add(...c.flatMap((x) => String(x).split(/\s+/)).filter(Boolean)); },
    removeClass(...c) { this.removeClasses(c); },
    removeClasses(c) { this.classList.remove(...c.filter(Boolean)); },
    toggleClass(c, on) { for (const x of [c].flat()) if (x) this.classList.toggle(x, !!on); },
    hasClass(c) { return this.classList.contains(c); },
    setAttr(k, v) { v == null || v === false ? this.removeAttribute(k) : this.setAttribute(k, v === true ? "" : String(v)); },
    setAttrs(o) { for (const [k, v] of Object.entries(o)) this.setAttr(k, v); },
    getAttr(k) { return this.getAttribute(k); },
    matchParent(s, last) {
      for (let el = this; el; el = el.parentElement) {
        if (el.matches(s)) return el;
        if (el === last) break;
      }
      return null;
    },
    getCssPropertyValue(p, pseudo) { return getComputedStyle(this, pseudo).getPropertyValue(p).trim(); },
    isActiveElement() { return this.ownerDocument.activeElement === this; },
  });
  const css = {
    setCssStyles(s) { Object.assign(this.style, s); },
    setCssProps(p) { for (const [k, v] of Object.entries(p)) this.style.setProperty(k, v); },
  };
  define(SVGElement.prototype, css);
  const on = function (type, selector, listener, options) {
    const wrapped = (e) => {
      const target = e.target instanceof Element ? e.target.closest(selector) : null;
      if (target && (this === document || this.contains(target))) listener.call(this, e, target);
    };
    if (!delegated.has(listener)) delegated.set(listener, []);
    delegated.get(listener).push({ el: this, type, selector, wrapped });
    this.addEventListener(type, wrapped, options);
  };
  const off = function (type, selector, listener, options) {
    for (const d of delegated.get(listener) ?? []) {
      if (d.el === this && d.type === type && d.selector === selector) this.removeEventListener(type, d.wrapped, options);
    }
  };
  define(Document.prototype, { on, off });
  define(HTMLElement.prototype, {
    ...css, on, off,
    show() { this.style.display = this.dataset.shownAs ?? ""; },
    hide() {
      if (this.style.display !== "none" && this.style.display) this.dataset.shownAs = this.style.display;
      this.style.display = "none";
    },
    toggle(v) { v ? this.show() : this.hide(); },
    toggleVisibility(v) { this.style.visibility = v ? "" : "hidden"; },
    isShown() { return !!this.offsetParent; },
    onClickEvent(fn, options) {
      this.addEventListener("click", fn, options);
      this.addEventListener("auxclick", fn, options);
    },
    onNodeInserted(fn, once) {
      let inside = this.isConnected;
      const check = () => {
        if (this.isConnected && !inside) {
          if (once) observer.disconnect();
          fn();
        }
        inside = this.isConnected;
      };
      const observer = new MutationObserver(check);
      observer.observe(document, { childList: true, subtree: true });
      return () => observer.disconnect();
    },
    onWindowMigrated() { return () => {}; },
    trigger(type) { this.dispatchEvent(new Event(type, { bubbles: true })); },
  });
  define(UIEvent.prototype, { instanceOf(type) { return this instanceof type; } });
  Object.defineProperties(UIEvent.prototype, {
    targetNode: { configurable: true, get() { return this.target; } },
    win: { configurable: true, get() { return window; } },
    doc: { configurable: true, get() { return document; } },
  });
  Object.assign(window, {
    createEl, createSvg,
    createDiv: (o, cb) => createEl("div", o, cb),
    createSpan: (o, cb) => createEl("span", o, cb),
    createFragment: (cb) => { const f = document.createDocumentFragment(); cb?.(f); return f; },
    fish: (s) => document.querySelector(s),
    fishAll: (s) => [...document.querySelectorAll(s)],
    isBoolean: (v) => typeof v === "boolean",
    ready: (fn) => (document.readyState === "loading" ? document.addEventListener("DOMContentLoaded", fn) : fn()),
    sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
    nextFrame: () => new Promise((r) => requestAnimationFrame(() => r())),
    activeWindow: window,
    activeDocument: document,
  });
}
