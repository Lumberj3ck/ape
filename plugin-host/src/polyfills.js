// What Chrome has and WebKit does not, for plugins that were only ever run in Chrome.
Symbol.dispose ??= Symbol("Symbol.dispose");
Symbol.asyncDispose ??= Symbol("Symbol.asyncDispose");

function stackClass(method, isAsync) {
  const collect = (errors, e) => (errors.length ? [new SuppressedError(e, errors[0])] : [e]);
  return class {
    #items = []; disposed = false;
    #add(fn) { if (this.disposed) throw new ReferenceError("The stack has already been disposed"); this.#items.push(fn); }
    use(v) { if (v != null) { const fn = (isAsync && v[Symbol.asyncDispose]) || v[Symbol.dispose]; if (typeof fn !== "function") throw new TypeError("The value cannot be disposed"); this.#add(() => fn.call(v)); } return v; }
    adopt(v, fn) { this.#add(() => fn(v)); return v; }
    defer(fn) { this.#add(fn); }
    move() { const next = new this.constructor(); next.#items = this.#items; this.#items = []; this.disposed = true; return next; }
    dispose() { let errors = []; if (this.disposed) return; this.disposed = true; for (const fn of this.#items.reverse()) try { fn(); } catch (e) { errors = collect(errors, e); } if (errors.length) throw errors[0]; }
    async disposeAsync() { let errors = []; if (this.disposed) return; this.disposed = true; for (const fn of this.#items.reverse()) try { await fn(); } catch (e) { errors = collect(errors, e); } if (errors.length) throw errors[0]; }
    [method]() { return isAsync ? this.disposeAsync() : this.dispose(); }
  };
}
window.SuppressedError ??= class SuppressedError extends Error { constructor(error, suppressed, message) { super(message); this.name = "SuppressedError"; this.error = error; this.suppressed = suppressed; } };
window.DisposableStack ??= stackClass(Symbol.dispose, false);
window.AsyncDisposableStack ??= stackClass(Symbol.asyncDispose, true);

// Not really shared: a worker gets a copy.
window.SharedArrayBuffer ??= class SharedArrayBuffer extends ArrayBuffer {
  get byteLength() { if (!(this instanceof SharedArrayBuffer)) throw new TypeError("not a SharedArrayBuffer"); return super.byteLength; }
};

// Some libraries read the call stack through Chrome's `Error.prepareStackTrace`.
const probe = {};
Error.prepareStackTrace = () => "ok";
Error.captureStackTrace?.(probe);
// Chrome works the stack out when it is first read.
const native = probe.stack === "ok";
delete Error.prepareStackTrace;
if (!native) {
  const capture = Error.captureStackTrace, site = (line) => {
    const [, name, file, row, column] = /^(.*?)@(.*?)(?::(\d+))?(?::(\d+))?$/.exec(line) ?? [null, line, "", 0, 0];
    return { getFileName: () => file, getLineNumber: () => Number(row) || null, getColumnNumber: () => Number(column) || null, getFunctionName: () => name || null, getMethodName: () => null, getTypeName: () => null, getThis: () => undefined, getFunction: () => undefined, getEvalOrigin: () => undefined, isNative: () => false, isEval: () => false, isToplevel: () => true, isConstructor: () => false, toString: () => line };
  };
  Error.captureStackTrace = (target, above) => {
    const prepare = Error.prepareStackTrace;
    Error.prepareStackTrace = undefined;
    if (capture) capture(target, above);
    else Object.defineProperty(target, "stack", { value: new Error().stack.split("\n").slice(1).join("\n"), writable: true, configurable: true });
    Error.prepareStackTrace = prepare;
    if (typeof prepare === "function") Object.defineProperty(target, "stack", { value: prepare(target, String(target.stack).split("\n").filter(Boolean).map(site)), writable: true, configurable: true });
  };
}
