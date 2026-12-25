// Behaviour of the plugin runtime itself. Needs `npm run build` first.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { after, before, test } from "node:test";
import { build } from "esbuild";
import { closeBrowser, openPage } from "./browser.js";

const dist = (f) => readFile(new URL(`../dist/${f}`, import.meta.url), "utf8");
let files;
before(async () => {
  const memory = (await build({ entryPoints: [new URL("../src/memory.js", import.meta.url).pathname], bundle: true, write: false, format: "iife", globalName: "memory" })).outputFiles[0].text;
  files = {
    "": ["text/html", "<!doctype html><title>t</title><link rel=stylesheet href=host.css><body></body><script src=host.js></script><script src=memory.js></script>"],
    "host.js": ["text/javascript", await dist("host.js")], "host.css": ["text/css", await dist("host.css")], "mathjax.js": ["text/javascript", await dist("mathjax.js")], "mermaid.js": ["text/javascript", await dist("mermaid.js")], "memory.js": ["text/javascript", memory],
  };
});
after(closeBrowser);

/** Runs `body` in a page with a started app on the given vault. */
async function inApp(vault, body) {
  const page = await openPage(files);
  try {
    const result = await page.evaluate(`(async () => {
      const app = await vellumStart(memory.memoryBackend(${JSON.stringify(vault)})), o = window.require("obsidian");
      const file = (p) => app.vault.getFileByPath(p), read = (p) => app.vault.read(file(p));
      ${body}
    })()`);
    assert.deepEqual(page.errors, []);
    return result;
  } finally { page.close(); }
}

test("editor styles Markdown and fits the window", async () => {
  const r = await inApp({ "A.md": "---\nk: v\n---\n# Title\n\n**bold** `code`\n" }, `
    await app.workspace.getLeaf().openFile(file("A.md"));
    await sleep(300);
    const box = (s) => document.querySelector(s).getBoundingClientRect();
    const root = box(".mod-root"), content = box(".cm-content");
    const all = (s) => [...document.querySelectorAll(".cm-content " + s)].map((e) => e.textContent).join(""), size = (s) => parseFloat(getComputedStyle(document.querySelector(s)).fontSize);
    return { header: all(".cm-header-1"), bigger: size(".cm-header-1") > size(".cm-content"), strong: all(".cm-strong"), weight: getComputedStyle(document.querySelector(".cm-strong")).fontWeight >= 600, code: all(".cm-inline-code"),
      overflow: document.documentElement.scrollWidth - innerWidth, right: root.right - innerWidth, centred: Math.abs((content.left + content.right) - (root.left + root.right)) < 24, status: box(".status-bar").bottom <= innerHeight };`);
  assert.deepEqual(r, { header: "Title", bigger: true, strong: "bold", weight: true, code: "code", overflow: 0, right: 0, centred: true, status: true });
});

test("metadata has the documented shape", async () => {
  const text = "---\ntags: [x]\nup: \"[[B]]\"\n---\n# H\n\n[[B|shown]] ![[p.png]] #t `#no` [m](B.md)\n\n- [x] a ^id\n  - b\n";
  const m = await inApp({ "A.md": text, "B.md": "" }, `return app.metadataCache.getFileCache(file("A.md"));`);
  assert.deepEqual(m.frontmatter, { tags: ["x"], up: "[[B]]" });
  assert.deepEqual(m.frontmatterLinks, [{ key: "up", link: "B", original: "[[B]]", displayText: "B" }]);
  assert.deepEqual(m.links.map((l) => [l.link, l.displayText]), [["B", "shown"], ["B.md", "m"]]);
  for (const x of [...m.links, ...m.embeds]) assert.equal(text.slice(x.position.start.offset, x.position.end.offset), x.original);
  assert.deepEqual(m.tags.map((t) => t.tag), ["#t"]);
  assert.deepEqual([m.headings[0].heading, m.headings[0].level, m.headings[0].position.start.line], ["H", 1, 4]);
  assert.deepEqual(m.listItems.map((i) => [i.task, i.parent, i.id]), [["x", -8, "id"], [undefined, 8, undefined]]);
  assert.equal(m.blocks.id.id, "id");
});

test("renaming a note updates links and nothing else", async () => {
  const r = await inApp({ "A.md": "[[Old]] [[Old#H|x]] ![[Old]] [m](Old.md) [[Older]] `[[Old]]`", "Old.md": "[[Old]]", "Older.md": "", "d/x.md": "" }, `
    await app.fileManager.renameFile(file("Old.md"), "d/New.md");
    return [await read("A.md"), await read("d/New.md"), file("Old.md")];`);
  assert.deepEqual(r, ["[[New]] [[New#H|x]] ![[New]] [m](d/New.md) [[Older]] `[[Old]]`", "[[New]]", null]);
});

test("links resolve the same way as in the native app", async () => {
  const vault = { "Home.md": "", "a/Note.md": "", "a/b/Note.md": "", "a/b/Only.md": "", "img/p.png": "", "Note.v2.md": "", "a/b/src.md": "" };
  const cases = [["only", "Home.md", "a/b/Only.md"], ["Note", "Home.md", "a/Note.md"], ["b/Note", "Home.md", "a/b/Note.md"], ["Note", "a/b/src.md", "a/b/Note.md"], ["../Note.md", "a/b/src.md", "a/Note.md"], ["p.png", "Home.md", "img/p.png"], ["Note.v2", "Home.md", "Note.v2.md"], ["", "Home.md", "Home.md"], ["x/Only", "Home.md", null]];
  const r = await inApp(vault, `return ${JSON.stringify(cases)}.map(([l, s]) => app.metadataCache.getFirstLinkpathDest(l, s)?.path ?? null);`);
  assert.deepEqual(r, cases.map((c) => c[2]));
});

test("front matter edits keep the body", async () => {
  const r = await inApp({ "A.md": "---\na: 1\n---\nbody\n", "B.md": "only body" }, `
    await app.fileManager.processFrontMatter(file("A.md"), (f) => { f.b = [1, 2]; });
    await app.fileManager.processFrontMatter(file("B.md"), (f) => { f.x = "y"; });
    return [await read("A.md"), await read("B.md")];`);
  assert.deepEqual(r, ["---\na: 1\nb:\n  - 1\n  - 2\n---\nbody\n", "---\nx: y\n---\nonly body"]);
});

test("typing is saved, and edits from elsewhere reach the editor", async () => {
  const r = await inApp({ "A.md": "one" }, `
    await app.workspace.getLeaf().openFile(file("A.md"));
    const view = app.workspace.getActiveViewOfType(o.MarkdownView);
    view.editor.replaceRange(" two", { line: 0, ch: 3 });
    await view.save();
    const saved = await read("A.md");
    await app.vault.modify(file("A.md"), "outside");
    await sleep(50);
    return [saved, view.editor.getValue()];`);
  assert.deepEqual(r, ["one two", "outside"]);
});

test("formatting commands toggle", async () => {
  const r = await inApp({ "A.md": "word\nitem" }, `
    await app.workspace.getLeaf().openFile(file("A.md"));
    const { editor } = app.workspace.activeEditor, out = [], log = () => out.push(editor.getValue());
    editor.setCursor(0, 2);
    editor.toggleMarkdownFormatting("bold"); log(); editor.toggleMarkdownFormatting("bold"); log();
    editor.setCursor(1, 0);
    editor.toggleCheckList(); log(); editor.toggleBulletList(); log(); editor.toggleBulletList(); log();
    return out;`);
  assert.deepEqual(r, ["**word**\nitem", "word\nitem", "word\n- [ ] item", "word\n- item", "word\nitem"]);
});

test("rendered Markdown is sanitised", async () => {
  const r = await inApp({ "A.md": "" }, `
    const el = createDiv();
    await o.MarkdownRenderer.render(app, "<img src=x onerror=\\"window.hacked=1\\"> <script>window.hacked=1</script>\\n\\n[x](javascript:alert(1)) [[A|note]]\\n\\n- [x] done\\n\\n> [!tip] Hey\\n> body", el, "A.md", new o.Component());
    return { hacked: window.hacked, bad: el.querySelectorAll("script,[onerror],[href^=javascript]").length, link: el.querySelector(".internal-link").dataset.href, task: el.querySelector(".task-list-item").dataset.task, callout: el.querySelector(".callout-title").textContent, body: el.querySelector(".callout-content").textContent.trim() };`);
  assert.deepEqual(r, { bad: 0, link: "A", task: "x", callout: "Hey", body: "body" });
});

test("rendered Markdown draws formulas, diagrams, footnotes and line breaks", async () => {
  const r = await inApp({ "A.md": "" }, `
    const show = async (md) => { const el = document.body.createDiv(); await o.MarkdownRenderer.render(app, md, el, "A.md", new o.Component()); return el; };
    const all = await show("One $x^2$ and \\\\$5 or $6 to $7.\\n\\n$$\\n\\\\frac{1}{2}\\n$$\\n\\nInside $$y$$ text\\n\\n> $$z$$\\n\\n\`$code$\`");
    const text = await show("a\\nb %%gone%% \`%%kept%%\`\\n\\n\`\`\`\\n%% also kept %%\\n\`\`\`\\n\\nNote[^1]\\n\\n[^1]: The foot");
    const chart = await show("\`\`\`mermaid\\ngraph TD; A-->B;\\n\`\`\`\\n\\n\`\`\`mermaid\\nnot a diagram\\n\`\`\`");
    return { inline: all.querySelectorAll(".math-inline.is-loaded mjx-container").length, block: all.querySelectorAll(".math-block.is-loaded mjx-container").length, money: all.textContent.includes("$5 or $6 to $7."), code: all.querySelector("code").textContent,
      breaks: text.querySelectorAll("p:first-child br").length, gone: !text.textContent.includes("gone"), kept: text.textContent.includes("%%kept%%") && text.textContent.includes("%% also kept %%"), foot: text.querySelector(".footnotes")?.textContent.includes("The foot"),
      svg: chart.querySelectorAll(".mermaid svg").length, error: chart.querySelectorAll(".code-block-error").length };`);
  assert.deepEqual(r, { inline: 1, block: 3, money: true, code: "$code$", breaks: 1, gone: true, kept: true, foot: true, svg: 1, error: 1 });
});

test("links and addresses never take the page away", async () => {
  const r = await inApp({ "A.md": "[[B#Two|b]] [w](https://example.com/x) <https://example.org>", "B.md": "# One\n\n# Two" }, `
    const click = (el, init) => el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...init }));
    const settle = () => new Promise((r) => setTimeout(r, 150)), { opened } = app.backend, said = [], at = location.href;
    const leaf = app.workspace.getLeaf();
    await leaf.openFile(file("A.md"));
    const el = document.body.createDiv();
    await o.MarkdownRenderer.render(app, await read("A.md"), el, "A.md", new o.Component());
    for (const a of el.querySelectorAll("a")) click(a);
    await settle();
    const shown = app.workspace.getActiveFile().path;
    const popup = window.open("https://example.net/popup");
    window.location.href = "https://example.net/away";
    await settle();
    const own = new (class extends o.Plugin {})(app, { id: "p", name: "p" });
    own.registerObsidianProtocolHandler("hey", (p) => said.push(p));
    window.open("obsidian://hey?x=1%202");
    window.open("obsidian://new?name=New&content=text&silent");
    await settle();
    return { opened, shown, popup, said, text: await read("New.md"), here: location.href === at };`);
  assert.deepEqual(r, { opened: ["https://example.com/x", "https://example.org/", "https://example.net/popup", "https://example.net/away"], shown: "B.md", popup: null, said: [{ x: "1 2", action: "hey" }], text: "text", here: true });
});

test("ciphers and derived keys match Node's", async () => {
  const node = await import("node:crypto"), key = Buffer.alloc(32, 7), run = (c, short) => {
    const out = {};
    for (const mode of ["cbc", "ctr", "gcm"]) {
      const iv = Buffer.alloc(mode === "gcm" ? 12 : 16, 3), e = c.createCipheriv(`aes-256-${mode}`, key, iv);
      if (mode === "gcm") e.setAAD(Buffer.from("more"));
      const text = e.update("hé", "utf8", "hex") + e.update("llo", "utf8", "hex") + e.final("hex"), d = c.createDecipheriv(`aes-256-${mode}`, key, iv);
      if (mode === "gcm") { d.setAAD(Buffer.from("more")); d.setAuthTag(e.getAuthTag()); }
      out[mode] = [text, mode === "gcm" ? e.getAuthTag().toString("hex") : "", d.update(text, "hex", "utf8") + d.final("utf8")];
    }
    out.keys = [c.pbkdf2Sync("pass", "salt", 1000, 32, "sha256").toString("hex"), c.scryptSync("pass", "salt", 32).toString("hex")];
    return out;
  };
  const code = `const Buffer = window.Buffer, key = Buffer.alloc(32, 7); return (${run.toString()})(require("crypto"));`;
  assert.deepEqual(await inApp({ "A.md": "" }, code), run(node));
});

test("math loads on request", async () => {
  assert.equal(await inApp({ "A.md": "" }, `await o.loadMathJax(); const el = o.renderMath("x^2", true); await o.finishRenderMath(); return el.tagName;`), "MJX-CONTAINER");
});

test("fs reaches the vault and nothing else", async () => {
  const r = await inApp({ "a/A.md": "hi" }, `
    const fs = require("fs").promises, code = (p) => p.then(() => "ok", (e) => e.code);
    return [await fs.readFile("/vault/a/A.md", "utf8"), await fs.readdir("/vault/a"), await code(fs.readFile("/etc/passwd")), await code(fs.readFile("/vault/../etc/passwd")), await code(fs.writeFile("/tmp/x", "")), await code(fs.access("/vault/none"))];`);
  assert.deepEqual(r, ["hi", ["A.md"], "EACCES", "EACCES", "EACCES", "ENOENT"]);
});

test("fs works in every style", async () => {
  const r = await inApp({ "a/A.md": "hello" }, `
    const fs = require("fs"), zlib = require("zlib"), text = (s) => new Promise((yes, no) => { let t = ""; s.on("data", (d) => (t += d)); s.on("end", () => yes(t)); s.on("error", no); });
    const out = [fs.readFileSync("/vault/a/A.md", "utf8"), fs.existsSync("/vault/x"), fs.statSync("/vault/a").isDirectory()];
    fs.writeFileSync("/vault/b.txt", "one\\n"); fs.appendFileSync("/vault/b.txt", "two");
    fs.renameSync("/vault/b.txt", "/vault/a/A.md");
    out.push(await text(fs.createReadStream("/vault/a/A.md", { encoding: "utf8" })));
    await new Promise((yes, no) => { const w = fs.createWriteStream("/vault/c.txt"); w.on("error", no); w.write("x"); w.end("y", yes); });
    out.push(await new Promise((yes) => fs.readFile("/vault/c.txt", "utf8", (e, t) => yes(t))));
    const fd = fs.openSync("/vault/c.txt", "r+"), b = Buffer.alloc(1);
    fs.readSync(fd, b, 0, 1, 1); fs.writeSync(fd, "Z", 0); fs.closeSync(fd);
    out.push(b.toString(), fs.readFileSync("/vault/c.txt", "utf8"), fs.readdirSync("/vault", { recursive: true }));
    for (const f of [() => fs.readFileSync("/etc/passwd"), () => fs.mkdirSync("/vault/a"), () => fs.unlinkSync("/vault/none")]) try { f(); } catch (e) { out.push(e.code); }
    out.push(zlib.gunzipSync(zlib.gzipSync("packed")).toString(), zlib.brotliDecompressSync(Buffer.from("CwKAaGVsbG8D", "base64")).toString());
    return out;`);
  assert.deepEqual(r, ["hello", false, true, "one\ntwo", "xy", "y", "Zy", ["a", "a/A.md", "c.txt"], "EACCES", "EEXIST", "ENOENT", "packed", "hello"]);
});

test("without full access, programs and servers fail as Node reports it", async () => {
  const r = await inApp({ "A.md": "" }, `
    const cp = require("child_process"), code = (f) => new Promise(f).then((e) => e?.code);
    return [await code((yes) => cp.exec("ls", yes)), await code((yes) => cp.spawn("ls").on("error", yes)), cp.spawnSync("ls").error.code, await code((yes) => require("http").createServer().on("error", yes).listen(0))];`);
  assert.deepEqual(r, ["EACCES", "EACCES", "EACCES", "EACCES"]);
});

test("notes can be embedded, whole or in part", async () => {
  const r = await inApp({ "A.md": "", "B.md": "# One\nfirst\n# Two\nsecond [[A]]\n", "Loop.md": "x ![[Loop]]" }, `
    const show = async (md) => { const el = createDiv(); await o.MarkdownRenderer.render(app, md, el, "A.md", new o.Component()); return el.textContent.replace(/\\s+/g, " ").trim(); };
    return [await show("![[B]]"), await show("![[B#One]]"), (await show("![[Loop]]")).match(/x/g).length];`);
  assert.deepEqual(r, ["One first Two second A", "One first", 4]);
});

test("a plugin can be turned off and on again", async () => {
  const r = await inApp({ "A.md": "", ".obsidian/plugins/p/manifest.json": '{"id":"p","name":"P"}', ".obsidian/plugins/p/main.js": 'const o = require("obsidian"); module.exports = class extends o.Plugin { onload() { window.count = (window.count ?? 0) + 1; } }' }, `
    await app.plugins.enablePluginAndSave("p"); await app.plugins.disablePlugin("p");
    const off = app.plugins.getPlugin("p"); await app.plugins.enablePlugin("p");
    return [off, window.count, app.plugins.getPlugin("p").manifest.name, await app.vault.adapter.read(".obsidian/community-plugins.json")];`);
  assert.deepEqual(r, [null, 2, "P", '[\n  "p"\n]']);
});

test("a canvas opens, changes and keeps what it does not know", async () => {
  const canvas = { nodes: [{ id: "a", type: "text", text: "**hi**", x: 0, y: 0, width: 200, height: 100, custom: 1 }, { id: "b", type: "file", file: "A.md", x: 400, y: 0, width: 200, height: 100 }], edges: [{ id: "e", fromNode: "a", toNode: "b", label: "to" }], other: true };
  const r = await inApp({ "A.md": "inside", "C.canvas": JSON.stringify(canvas), "Bad.canvas": "{ not json" }, `
    await app.workspace.getLeaf().openFile(file("C.canvas"));
    await sleep(100);
    const { view } = app.workspace.activeLeaf, before = await read("C.canvas");
    await view.save();
    const untouched = before === await read("C.canvas"), shown = [...document.querySelectorAll(".canvas-node-content")].map((e) => e.textContent.trim());
    view.canvas.nodes.get("a").moveTo({ x: 10.4, y: 5 });
    view.canvas.removeNode(view.canvas.nodes.get("b"));
    await view.save();
    const saved = JSON.parse(await read("C.canvas"));
    await app.workspace.getLeaf().openFile(file("Bad.canvas"));
    await app.workspace.getLeaf().openFile(file("A.md"));
    return { untouched, shown, saved, bad: await read("Bad.canvas") };`);
  assert.deepEqual(r, { untouched: true, shown: ["hi", "inside"], saved: { other: true, nodes: [{ ...canvas.nodes[0], x: 10, y: 5 }], edges: [] }, bad: "{ not json" });
});

test("the file list follows the vault and keeps its elements", async () => {
  const r = await inApp({ "b.md": "", "a.md": "", "Dir/c.md": "", "p.png": "" }, `
    await app.workspace.getLeftLeaf().setViewState({ type: "file-explorer" });
    const { view } = app.workspace.getLeavesOfType("file-explorer")[0], shown = () => [...view.navFileContainerEl.querySelectorAll(".tree-item-inner")].map((e) => e.textContent), out = [shown()];
    view.fileItems["Dir"].selfEl.click();
    const el = view.fileItems["b.md"].el;
    await app.vault.rename(file("b.md"), "Dir/z.md");
    await app.vault.create("n.md", "");
    await app.vault.delete(file("a.md"));
    await sleep(60);
    return [...out, shown(), view.fileItems["Dir/z.md"].el === el, view.fileItems["b.md"] === undefined];`);
  assert.deepEqual(r, [["Dir", "a", "b", "p"], ["Dir", "c", "z", "n", "p"], true, true]);
});

test("gaps between WebKit and Chrome are filled the same way in both", async () => {
  const page = await openPage({ ...files, "": ["text/html", "<body><script>delete window.DisposableStack; delete window.SharedArrayBuffer; delete window.SuppressedError; Error.captureStackTrace = undefined;</script><script src=host.js></script>"] });
  try {
    assert.deepEqual(await page.evaluate(`(() => {
      const order = [], s = new DisposableStack();
      s.defer(() => order.push(1)); s.use({ [Symbol.dispose]: () => order.push(2) }); s.dispose(); s.dispose();
      Error.prepareStackTrace = (_, sites) => sites;
      const o = {}; Error.captureStackTrace(o); delete Error.prepareStackTrace;
      const size = Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, "byteLength").get;
      let refused = false; try { size.call(new ArrayBuffer(4)); } catch { refused = true; }
      return [order, typeof o.stack[0].getFileName(), new Int32Array(new SharedArrayBuffer(8)).length, refused];
    })()`), [[2, 1], "string", 2, true]);
  } finally { page.close(); }
});

/** The editor's tokens as "text: class names" and its line classes. */
const TOKENS = `(() => {
  const { syntaxTree, tokenClassNodeProp, lineClassNodeProp } = require("@codemirror/language"), { cm } = app.workspace.activeEditor.editor, tokens = [], lines = [];
  syntaxTree(cm.state).iterate({ enter: (n) => {
    const t = n.type.prop(tokenClassNodeProp), l = n.type.prop(lineClassNodeProp);
    if (t) tokens.push(cm.state.sliceDoc(n.from, n.to) + ": " + n.type.name); if (l) lines.push(cm.state.sliceDoc(n.from, n.to) + ": " + n.type.name);
  } });
  return { tokens, lines };
})()`;
test("tokens have the names plugins look for", async () => {
  const r = await inApp({ "A.md": "---\nk: 1\n---\n# T\n**a [[N|s]]** #x/y $a_b$ ==h== `[[c]]`\n%%no [[x]]\n#z%% **b**\n```js\n[[q]] #t\n```\n- [ ] one\n" }, `await app.workspace.getLeaf().openFile(file("A.md")); return ${TOKENS};`);
  assert.deepEqual(r.tokens, [
    "---: def_hmd-frontmatter", "k: atom_hmd-frontmatter", ":: hmd-frontmatter_meta", " 1: hmd-frontmatter_number", "---: def_hmd-frontmatter",
    "# : formatting_formatting-header_formatting-header-1_header_header-1", "T: header_header-1",
    "**: formatting_formatting-strong_strong", "a : strong", "[[: formatting-link_formatting-link-start_strong", "N: hmd-internal-link_link-has-alias_strong", "|: hmd-internal-link_link-alias-pipe_strong", "s: hmd-internal-link_link-alias_strong", "]]: formatting-link_formatting-link-end_strong", "**: formatting_formatting-strong_strong",
    "#: formatting_formatting-hashtag_hashtag-begin_hashtag_meta_tag-xy", "x/y: hashtag-end_hashtag_meta_tag-xy",
    "$: formatting_formatting-math_formatting-math-begin_keyword_math", "a_b: math", "$: formatting_formatting-math_formatting-math-end_keyword_math_math-",
    "==: formatting_formatting-highlight_highlight", "h: highlight", "==: formatting_formatting-highlight_highlight",
    "`: formatting_formatting-code_inline-code", "[[c]]: inline-code", "`: formatting_formatting-code_inline-code",
    "%%: comment_formatting", "no [[x]]: comment", "#z: comment", "%%: comment_formatting", "**: formatting_formatting-strong_strong", "b: strong", "**: formatting_formatting-strong_strong",
    "```js: formatting_formatting-code-block_hmd-codeblock", "[[q]] #t: hmd-codeblock", "```: formatting_formatting-code-block_hmd-codeblock",
    "- : formatting_formatting-list_formatting-list-ul_list-1", "[ ]: formatting_formatting-task_meta", " one: list-1",
  ]);
  assert.deepEqual(r.lines, [
    "# T: HyperMD-header_HyperMD-header-1", "```js: HyperMD-codeblock_HyperMD-codeblock-begin_HyperMD-codeblock-begin-bg_HyperMD-codeblock-bg", "[[q]] #t: HyperMD-codeblock_HyperMD-codeblock-bg",
    "```: HyperMD-codeblock_HyperMD-codeblock-bg_HyperMD-codeblock-end_HyperMD-codeblock-end-bg", "- [ ] one: HyperMD-list-line_HyperMD-list-line-1",
  ]);
});

test("live preview hides markup, draws blocks, and shows the source at the cursor", async () => {
  const r = await inApp({ "A.md": "first\n**b** [[N|alias]] [web](https://x.y)\n- [ ] task\n- item\n\n| a |\n| - |\n| 1 |\n\n```box\nhello\n```\nend" }, `
    class P extends o.Plugin { onload() { this.registerMarkdownCodeBlockProcessor("box", (t, el) => { el.createDiv({ cls: "box", text: t.trim().toUpperCase() }); }); } }
    await app.workspace.getLeaf().openFile(file("A.md"));
    const view = app.workspace.activeLeaf.view, { cm } = view.editor, look = () => [...cm.contentDOM.children].map((e) => e.innerText.replace(/\\s+/g, " ").trim());
    const p = new P(app, { id: "p", name: "p" }), out = [look()];
    p.load(); await sleep(50); out.push(look()[7] ?? look().at(-2));
    cm.contentDOM.querySelector(".task-list-item-checkbox").click();
    out.push(cm.state.doc.line(3).text);
    cm.focus(); view.editor.setCursor(1, 0); await sleep(30); out.push(look()[1]);
    view.editor.setCursor(10, 0); await sleep(30); out.push(look().includes("hello"));
    await view.setState({ ...view.getState(), source: true }); out.push(look()[1]);
    p.unload();
    return out;`);
  assert.deepEqual(r, [["first", "b alias web", "task", "• item", "", "a 1", "", "```box", "hello", "```", "end"], "HELLO </>", "- [x] task", "**b** [[N|alias]] [web](https://x.y)", true, "**b** [[N|alias]] [web](https://x.y)"]);
});

test("Enter continues lists and ends empty ones", async () => {
  const r = await inApp({ "A.md": "- [x] a\n9. b" }, `
    await app.workspace.getLeaf().openFile(file("A.md"));
    const { editor } = app.workspace.activeEditor, enter = () => editor.cm.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", keyCode: 13, bubbles: true, cancelable: true }));
    editor.setCursor(1, 4); enter(); editor.setCursor(0, 7); enter(); const one = editor.getValue(); enter();
    return [one, editor.getValue()];`);
  assert.deepEqual(r, ["- [x] a\n- [ ] \n9. b\n10. ", "- [x] a\n\n9. b\n10. "]);
});

test("typing survives changes made elsewhere", async () => {
  const r = await inApp({ "A.md": "one\ntwo\nthree\n", "B.md": "one\n" }, `
    const leaf = app.workspace.getLeaf(), out = {};
    await leaf.openFile(file("A.md"));
    const { view } = leaf, type = (t) => view.editor.setValue(t);
    // Different places: both changes stay.
    type("one!\\ntwo\\nthree\\n");
    await app.vault.modify(file("A.md"), "one\\ntwo\\nthree\\nfour\\n");
    await sleep(50);
    out.merged = view.getViewData();
    await view.save();
    out.saved = await read("A.md");
    // The same event again must not undo anything.
    type("typed");
    app.vault.trigger("modify", file("A.md"));
    await sleep(50);
    out.kept = view.getViewData();
    await view.save();
    // The same place: the file wins and the typed text gets a file of its own.
    await leaf.openFile(file("B.md"));
    type("mine\\n");
    await app.vault.modify(file("B.md"), "theirs\\n");
    await sleep(50);
    out.shown = view.getViewData();
    out.copy = await read("B (my version).md");
    out.b = await read("B.md");
    return out;`);
  assert.deepEqual(r, { merged: "one!\ntwo\nthree\nfour\n", saved: "one!\ntwo\nthree\nfour\n", kept: "typed", shown: "theirs\n", copy: "mine\n", b: "theirs\n" });
});

test("community plugins can be installed, updated and refused", async () => {
  const r = await inApp({ ".obsidian/plugins/old/manifest.json": "{\"id\":\"old\",\"name\":\"Old\",\"version\":\"1.0.0\"}", ".obsidian/plugins/old/main.js": "module.exports=class extends require('obsidian').Plugin{}" }, `
    const raw = "https://raw.githubusercontent.com/", gh = "https://github.com/";
    const manifest = (id, version, min) => JSON.stringify({ id, name: id, version, minAppVersion: min ?? "1.0.0" });
    const main = "module.exports=class extends require('obsidian').Plugin{onload(){window.ran=(window.ran??0)+1}}";
    const web = {
      [raw + "obsidianmd/obsidian-releases/HEAD/community-plugins.json"]: JSON.stringify([
        { id: "good", name: "Good one", author: "a", description: "d", repo: "u/good" }, { id: "../bad", name: "Bad path", author: "a", description: "d", repo: "u/bad" }, { id: "liar", name: "Liar", author: "a", description: "d", repo: "u/liar" }]),
      [raw + "u/good/HEAD/manifest.json"]: manifest("good", "3.0.0", "99.0.0"), [raw + "u/good/HEAD/versions.json"]: JSON.stringify({ "3.0.0": "99.0.0", "1.9.0": "1.0.0", "1.10.0": "1.0.0" }),
      [gh + "u/good/releases/download/1.10.0/manifest.json"]: manifest("good", "1.10.0"), [gh + "u/good/releases/download/1.10.0/main.js"]: main,
      [raw + "u/liar/HEAD/manifest.json"]: manifest("good", "1.0.0"),
    };
    app.backend.request = async ({ url }) => ({ status: url in web ? 200 : 404, headers: {}, body: new TextEncoder().encode(web[url] ?? "").buffer });
    app.setting.open();
    const tab = app.setting.openTabById("community-plugins");
    await sleep(50);
    const search = async (q) => { const i = tab.containerEl.querySelector("input[type=search]"); i.value = q; i.dispatchEvent(new Event("input")); await sleep(50); };
    const button = (text) => [...tab.containerEl.querySelectorAll("button")].find((b) => b.textContent === text);
    const out = { first: tab.containerEl.textContent.includes("Old") };
    for (const q of ["bad", "liar", "good"]) { await search(q); button("Install and turn on").click(); await sleep(150); }
    out.ran = window.ran; out.enabled = JSON.parse(await app.vault.adapter.read(".obsidian/community-plugins.json"));
    out.version = JSON.parse(await app.vault.adapter.read(".obsidian/plugins/good/manifest.json")).version;
    out.folders = (await app.vault.adapter.list(".obsidian/plugins")).folders.sort();
    out.notices = [...document.querySelectorAll(".notice")].map((n) => n.textContent);
    return out;`);
  assert.deepEqual(r.notices, ["This plugin's name or address is not valid", "The plugin calls itself “good”, not “liar”", "Good one is on"]);
  assert.deepEqual({ ...r, notices: 0 }, { first: true, ran: 1, enabled: ["good"], version: "1.10.0", folders: [".obsidian/plugins/good", ".obsidian/plugins/old"], notices: 0 });
});

test("themes and snippets of the vault are used", async () => {
  const r = await inApp({ ".obsidian/appearance.json": '{"cssTheme":"T","enabledCssSnippets":["one","gone"],"x":1}', ".obsidian/themes/T/theme.css": "body{--a:1}", ".obsidian/snippets/one.css": "body{--b:2}", ".obsidian/snippets/two.css": "body{--c:3}" }, `
    const now = () => ["--a", "--b", "--c"].map((v) => getComputedStyle(document.body).getPropertyValue(v).trim());
    const out = { first: now() };
    await app.customCss.setCssEnabledStatus("two", true);
    await app.customCss.setCssEnabledStatus("one", false);
    await app.customCss.setTheme("");
    out.then = now(); out.kept = JSON.parse(await app.vault.adapter.read(".obsidian/appearance.json"));
    return out;`);
  assert.deepEqual(r, { first: ["1", "2", ""], then: ["", "", "3"], kept: { cssTheme: "", enabledCssSnippets: ["gone", "two"], x: 1 } });
});

test("typing a link offers notes", async () => {
  const r = await inApp({ "A.md": "see [[ar]] x\n", "d/Garden.md": "", "Other.md": "" }, `
    const leaf = app.workspace.getLeaf();
    await leaf.openFile(file("A.md"));
    leaf.view.editor.focus();
    leaf.view.editor.setCursor({ line: 0, ch: 8 });
    await sleep(50);
    const shown = document.querySelector(".suggestion-container")?.textContent;
    document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    await sleep(20);
    return { shown, text: leaf.view.editor.getValue(), open: !!document.querySelector(".suggestion-container") };`);
  assert.deepEqual(r, { shown: "d/Garden", text: "see [[Garden]] x\n", open: false });
});
