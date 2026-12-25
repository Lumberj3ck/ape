// Node's ciphers and key derivation, which the web only has in a form that has to be awaited.
import { cbc, ctr, gcm } from "@noble/ciphers/aes.js";
import { pbkdf2 } from "@noble/hashes/pbkdf2.js";
import { scrypt } from "@noble/hashes/scrypt.js";
import { sha1 } from "@noble/hashes/legacy.js";
import { sha256, sha384, sha512 } from "@noble/hashes/sha2.js";
import { Buffer } from "buffer";

const bytes = (d, encoding) => new Uint8Array(typeof d === "string" ? Buffer.from(d, encoding) : d instanceof ArrayBuffer ? d : new Uint8Array(d.buffer, d.byteOffset, d.byteLength));
const later = (fn) => (...args) => { const cb = args.pop(); let r; try { r = fn(...args); } catch (e) { return void queueMicrotask(() => cb(e)); } queueMicrotask(() => cb(null, r)); };

export function pbkdf2Sync(password, salt, c, dkLen, digest) {
  const hash = { sha1, sha256, sha384, sha512 }[String(digest).toLowerCase().replace("-", "")];
  if (!hash) throw new Error(`Unsupported hash: ${digest}`);
  return Buffer.from(pbkdf2(hash, bytes(password), bytes(salt), { c, dkLen }));
}
export function scryptSync(password, salt, dkLen, o = {}) {
  return Buffer.from(scrypt(bytes(password), bytes(salt), { N: o.N ?? o.cost ?? 16384, r: o.r ?? o.blockSize ?? 8, p: o.p ?? o.parallelization ?? 1, dkLen }));
}

/** Everything is worked out in `final`, so `update` answers with nothing yet. */
class Cipher {
  #parts = []; #aad = []; #tag = null; #pad = true;
  constructor(algorithm, key, iv, encrypt) {
    const m = /^aes-?(128|192|256)-?(cbc|ctr|gcm)$/i.exec(algorithm);
    if (!m) throw new Error(`Unsupported cipher: ${algorithm}`);
    Object.assign(this, { mode: m[2].toLowerCase(), key: bytes(key), iv: bytes(iv), encrypt });
    if (this.key.length * 8 !== +m[1]) throw new RangeError("Invalid key length");
    if (this.mode === "gcm" ? !this.iv.length : this.iv.length !== 16) throw new TypeError("Invalid initialization vector");
  }
  update(data, from, to) { this.#parts.push(bytes(data, from)); return to ? "" : Buffer.alloc(0); }
  setAAD(d) { this.#aad.push(bytes(d)); return this; }
  setAutoPadding(on = true) { this.#pad = on; return this; }
  setAuthTag(tag) { this.#tag = bytes(tag); return this; }
  getAuthTag() { if (!this.#tag) throw new Error("Invalid state for operation getAuthTag"); return Buffer.from(this.#tag); }
  final(to) {
    const input = Buffer.concat(this.#parts), { mode, key, iv, encrypt } = this;
    let out;
    if (mode === "gcm") {
      if (!encrypt && !this.#tag) throw new Error("Unsupported state or unable to authenticate data");
      const c = gcm(key, iv, this.#aad.length ? Buffer.concat(this.#aad) : undefined);
      if (encrypt) { const all = c.encrypt(input); out = all.subarray(0, -16); this.#tag = all.slice(-16); } else out = c.decrypt(Buffer.concat([input, this.#tag]));
    } else {
      const c = mode === "cbc" ? cbc(key, iv, { disablePadding: !this.#pad }) : ctr(key, iv);
      out = encrypt ? c.encrypt(input) : c.decrypt(input);
    }
    this.#parts = [];
    return to ? Buffer.from(out).toString(to) : Buffer.from(out);
  }
}

export const ciphers = {
  pbkdf2Sync, scryptSync, pbkdf2: later(pbkdf2Sync), scrypt: later(scryptSync),
  createCipheriv: (a, k, iv) => new Cipher(a, k, iv, true), createDecipheriv: (a, k, iv) => new Cipher(a, k, iv, false),
  getCiphers: () => [128, 192, 256].flatMap((n) => ["cbc", "ctr", "gcm"].map((m) => `aes-${n}-${m}`)),
};
