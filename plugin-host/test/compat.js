// Loads real community plugins in a sandboxed Chrome and reports what fails.
//   node test/compat.js <folder of ID.js.txt, ID.manifest.json, ID.styles.css> [out.json] [id ...]
import { readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { build } from "esbuild";
import { common } from "../bundle.js";
import { closeBrowser, openPage } from "./browser.js";

const [dir, out, ...only] = process.argv.slice(2);
const bundle = async (entry) => (await build({ entryPoints: [new URL(entry, import.meta.url).pathname], ...common, write: false })).outputFiles[0].text;
const libraries = Object.fromEntries(await Promise.all(["mermaid.js", "prism.js", "pdf.js", "mathjax.js"].map(async (f) => [f, await readFile(new URL(`../dist/${f}`, import.meta.url), "utf8")])));
const [host, exercise] = await Promise.all([bundle("../src/main.js"), bundle("exercise.js")]);
const ids = (await readdir(dir)).filter((f) => f.endsWith(".js.txt")).map((f) => f.slice(0, -7)).filter((id) => !only.length || only.includes(id));

async function run(id) {
  const file = (ext) => readFile(join(dir, `${id}.${ext}`), "utf8").catch(() => null);
  const [code, manifest, css] = await Promise.all([file("js.txt"), file("manifest.json"), file("styles.css")]);
  const page = await openPage({
    ...Object.fromEntries(Object.entries(libraries).map(([name, text]) => [name, ["text/javascript", text]])),
    "": ["text/html", "<!doctype html><title>t</title><body></body><script src=host.js></script><script src=exercise.js></script>"],
    "host.js": ["text/javascript", host], "exercise.js": ["text/javascript", exercise], "plugin.js": ["text/plain", code], "styles.css": ["text/plain", css ?? ""],
  });
  try {
    if (page.errors.length) return { id, loaded: false, errors: page.errors.map((message) => ({ stage: "runtime", message })) };
    const meta = { name: id, version: "1.0.0", minAppVersion: "1.0.0", author: "", description: "", ...JSON.parse(manifest ?? "{}"), id };
    const call = page.evaluate(`(async () => exercise(${JSON.stringify(meta)}, await (await fetch("plugin.js")).text(), await (await fetch("styles.css")).text()))()`);
    return (await Promise.race([call, new Promise((yes) => setTimeout(yes, 45000, null))])) ?? { id, loaded: false, errors: [{ stage: "hang", message: "The page stopped responding", stack: await page.stuck() }] };
  } finally { page.close(); }
}

const results = [], queue = [...ids];
try {
  await Promise.all(Array.from({ length: 5 }, async () => { for (let id; (id = queue.shift()); ) results.push(await run(id).catch((e) => ({ id, loaded: false, errors: [{ stage: "harness", message: e.message }] }))); }));
} finally { await closeBrowser(); }
const loaded = results.filter((r) => r.loaded), clean = loaded.filter((r) => !r.errors.length);
console.log(`${results.length} plugins: ${loaded.length} load, ${clean.length} run with no errors`);
if (out) await writeFile(out, JSON.stringify(results, null, 1));
const groups = Map.groupBy(results.flatMap((r) => r.errors.map((e) => ({ id: r.id, ...e }))), (e) => e.message.replace(/\d+/g, "N").slice(0, 140));
for (const [message, list] of [...groups].sort((a, b) => new Set(b[1].map((e) => e.id)).size - new Set(a[1].map((e) => e.id)).size).slice(0, 45)) {
  const who = [...new Set(list.map((e) => e.id))];
  console.log(`${String(who.length).padStart(3)}  ${message}\n       ${list[0].stage} | ${who.slice(0, 4).join(", ")}`);
}
process.exit(0);
