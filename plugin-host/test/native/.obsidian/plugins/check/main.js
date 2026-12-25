// Checks what only works in the real program. Run from the repository root with:
//   vellum-plugins --check --full-access plugin-host/test/native
const { Plugin, requestUrl } = require("obsidian");
const assert = require("assert"), fs = require("fs"), cp = require("child_process"), os = require("os"), path = require("path");
const { promisify } = require("util");

module.exports = class extends Plugin {
  async onload() {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vellum-check-"));
    try {
      // Blocking calls, including bytes that are not text.
      const bytes = Buffer.from(Array.from({ length: 256 }, (_, i) => i));
      fs.writeFileSync(path.join(dir, "b"), bytes);
      assert.ok(fs.readFileSync(path.join(dir, "b")).equals(bytes));
      assert.strictEqual(cp.execSync("cat", { input: "in", encoding: "utf8" }), "in");
      assert.strictEqual(cp.spawnSync("sh", ["-c", "exit 4"]).status, 4);
      assert.strictEqual(cp.spawnSync("no-such-program").error.code, "ENOENT");

      const script = path.join(dir, "hello.sh");
      await fs.promises.writeFile(script, "#!/bin/sh\necho \"hello $1\"\necho problem >&2\n");
      await fs.promises.chmod(script, 0o755);
      assert.deepStrictEqual({ ...(await promisify(cp.execFile)(script, ["you"], { cwd: dir })) }, { stdout: "hello you\n", stderr: "problem\n" });
      const cat = cp.spawn("cat"), parts = [];
      cat.stdout.on("data", (d) => parts.push(d));
      cat.stdin.write("a"); cat.stdin.end("b");
      assert.strictEqual(await new Promise((yes) => cat.on("close", yes)), 0);
      assert.strictEqual(Buffer.concat(parts).toString(), "ab");
      const sleeper = cp.spawn("sleep", ["30"]);
      setTimeout(() => sleeper.kill(), 20);
      assert.strictEqual(await new Promise((yes) => sleeper.on("exit", (c, s) => yes(s))), "SIGTERM");

      const server = require("http").createServer((req, res) => {
        let body = "";
        req.on("data", (d) => (body += d));
        req.on("end", () => { res.setHeader("X-Test", "1"); res.statusCode = 201; res.write(`${req.method} ${req.url} `); res.end(body); });
      });
      await new Promise((yes, no) => server.on("error", no).listen(0, yes));
      const r = await requestUrl({ url: `http://127.0.0.1:${server.address().port}/a?b`, method: "POST", body: "body" });
      assert.deepStrictEqual([r.status, r.text, r.headers["x-test"]], [201, "POST /a?b body", "1"]);
      await new Promise((yes) => server.close(yes));
    } finally { fs.rmSync(dir, { recursive: true }); }
    assert.ok(!fs.existsSync(dir));
  }
};
