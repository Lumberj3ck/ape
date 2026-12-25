// Value types of the Bases query API, and libraries that are loaded on request.

export class Value {
  static equals(a, b) { return a === b || !!a?.equals(b); }
  static looseEquals(a, b) { return String(a) === String(b); }
  equals(o) { return this.constructor === o?.constructor && this.toString() === o.toString(); }
  looseEquals(o) { return this.toString() === String(o); }
  isTruthy() { return true; }
  toString() { return ""; }
  renderTo(el) { el.setText(this.toString()); }
}
export class NotNullValue extends Value {}
export class NullValue extends Value { static value = new NullValue(); isTruthy() { return false; } }
export class PrimitiveValue extends NotNullValue {
  constructor(data) { super(); this.data = data; }
  isTruthy() { return !!this.data; }
  toString() { return String(this.data); }
}
export class StringValue extends PrimitiveValue {}
export class NumberValue extends PrimitiveValue {}
export class BooleanValue extends PrimitiveValue {}
export class TagValue extends StringValue {}
export class UrlValue extends StringValue {}
export class HTMLValue extends StringValue {}
export class IconValue extends StringValue {}
export class ImageValue extends StringValue {}
export class LinkValue extends StringValue {}
export class DateValue extends PrimitiveValue { get date() { return this.data; } static parseFromString(s) { const d = new Date(s); return isNaN(d) ? null : new DateValue(d); } dateOnly() { return new DateValue(new Date(this.data.toDateString())); } toString() { return window.moment(this.data).format("YYYY-MM-DD HH:mm"); } }
export class RelativeDateValue extends DateValue { toString() { return window.moment(this.data).fromNow(); } }
export class DurationValue extends PrimitiveValue { getMilliseconds() { return this.data; } }
export class RegExpValue extends PrimitiveValue {}
export class FileValue extends PrimitiveValue { toString() { return this.data.path; } }
export class ListValue extends PrimitiveValue { length() { return this.data.length; } get(i) { return this.data[i] ?? NullValue.value; } isTruthy() { return this.data.length > 0; } toString() { return this.data.join(", "); } }
export class ObjectValue extends PrimitiveValue { get(k) { return this.data[k] ?? NullValue.value; } toString() { return JSON.stringify(this.data); } }
export class BasesEntry {}
export class BasesEntryGroup {}
export class BasesQueryResult {}
export class BasesViewConfig {}
export class BasesView {}
export class QueryController {}
export class Tasks {
  #all = [];
  add(fn) { this.#all.push(fn()); }
  addPromise(p) { this.#all.push(p); }
  isEmpty() { return !this.#all.length; }
  promise() { return Promise.all(this.#all); }
}
export class CapacitorAdapter {}

const libraries = new Map();
/** Loads a separately built file once; it leaves its API on `window`. */
function library(file, name) {
  if (!libraries.has(file)) libraries.set(file, new Promise((yes, no) => {
    const script = createEl("script", { attr: { src: new URL(file, document.baseURI).href } });
    script.onload = () => yes(window[name]);
    script.onerror = () => { libraries.delete(file); no(new Error(`Could not load ${file}`)); };
    document.head.appendChild(script);
  }));
  return libraries.get(file);
}
export const loadMathJax = () => library("mathjax.js", "MathJax").then((m) => m.startup.promise.then(() => m));
export const loadMermaid = () => library("mermaid.js", "mermaid");
export const loadPrism = () => library("prism.js", "Prism");
export const loadPdfJs = () => library("pdf.js", "pdfjsLib");
export const loadPixi = async () => { throw new Error("Pixi is not bundled"); };
export const renderMath = (source, display) => {
  if (!window.MathJax?.tex2chtml) return createEl("span", { cls: "math", text: source });
  const el = window.MathJax.tex2chtml(source, { display });
  el.addClass("math", display ? "math-block" : "math-inline");
  return el;
};
export const finishRenderMath = async () => {
  if (!window.MathJax?.startup?.document) return;
  window.MathJax.startup.document.clear();
  window.MathJax.startup.document.updateDocument();
};
