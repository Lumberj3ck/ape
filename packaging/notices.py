#!/usr/bin/env python3
"""Writes the licences of everything that is built into Ape: notices.py PACKAGE TARGET FILE

Takes them from the sources that Cargo has downloaded.
"""
import json
import pathlib
import subprocess
import sys

package, target, out = sys.argv[1:]
root = pathlib.Path(__file__).resolve().parent.parent
meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target], cwd=root))
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# What ends up in the program: neither tools for building nor for tests.
todo = [next(p["id"] for p in packages.values() if p["name"] == package and not p["source"])]
seen = set()
while todo:
    one = todo.pop()
    if one in seen:
        continue
    seen.add(one)
    todo += [d["pkg"] for d in nodes[one]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""
NAMES = ("licen", "copying", "notice", "unlicense", "copyright", "ofl", "ufl")
texts = {}
for p in sorted((packages[i] for i in seen if packages[i]["source"]), key=lambda p: (p["name"], p["version"])):
    folder = pathlib.Path(p["manifest_path"]).parent
    files = {f for f in folder.rglob("*") if f.is_file() and f.name.lower().startswith(NAMES)
             and f.suffix.lower() not in (".rs", ".py", ".toml", ".json", ".html")}
    if p.get("license_file"):
        files.add((folder / p["license_file"]).resolve())
    found = False
    for f in sorted(files):
        text = f.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
        if len(text) > 100:
            texts.setdefault(text, []).append(f"{p['name']} {p['version']}")
            found = True
    p["found"] = found

listed = [packages[i] for i in seen if packages[i]["source"]]
listed.sort(key=lambda p: (p["name"], p["version"]))
line = "=" * 80
with open(out, "w", encoding="utf-8") as w:
    w.write("Ape contains the software and fonts below. Their sources are at the addresses given, and at\n"
            "https://crates.io/crates/NAME/VERSION. Their licences follow the list.\n\n")
    w.write("Fonts: Inter (OFL-1.1), Lucide (ISC), Open Sans (Apache-2.0). Themes: MarkText (MIT).\n"
            "The Rust standard library (MIT OR Apache-2.0), https://github.com/rust-lang/rust\n\n")
    for p in listed:
        authors = "" if p["found"] else "; by " + (", ".join(a.split(" <")[0] for a in p["authors"]) or "its authors")
        w.write(f"{p['name']} {p['version']} ({p['license'] or 'see below'}{authors})"
                f"{', ' + p['repository'] if p['repository'] else ''}\n")
    for f in sorted((root / "crates/ape-app/fonts").glob("LICENSE-*.txt")):
        w.write(f"\n{line}\n{f.stem.removeprefix('LICENSE-')}\n{line}\n\n{f.read_text('utf-8').strip()}\n")
    # Some packages name the MIT licence without its text.
    plain = [p for p in listed if not p["found"] and "MIT" in (p["license"] or "")]
    if plain:
        who = "\n".join(f"Copyright (c) {', '.join(a.split(' <')[0] for a in p['authors']) or 'the authors of ' + p['name']}"
                        f" ({p['name']} {p['version']})" for p in plain)
        w.write(f"\n{line}\nMIT License\n{line}\n\n{who}\n\n{MIT}\n")
    for text, users in sorted(texts.items(), key=lambda t: t[1]):
        w.write(f"\n{line}\n{', '.join(dict.fromkeys(users))}\n{line}\n\n{text}\n")
without = [f"{p['name']} ({p['license']})" for p in listed if not p["found"]]
print(f"{len(listed)} packages, {len(texts)} licence texts; no text in: {', '.join(without) or 'none'}", file=sys.stderr)
