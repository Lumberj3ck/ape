#!/usr/bin/env python3
"""Finds calls that the oldest supported Android does not have: android-calls.py SDK_PLATFORM MIN_API CLASSES"""
import pathlib
import re
import subprocess
import sys
import xml.etree.ElementTree as xml

platform, least, classes = pathlib.Path(sys.argv[1]), int(sys.argv[2]), pathlib.Path(sys.argv[3])
api = {c.get("name"): c for c in xml.parse(platform / "data/api-versions.xml").getroot().iter("class")}
# d8 replaces these for older versions.
REPLACED = {"java/lang/Record", "java/lang/runtime/ObjectMethods", "java/lang/invoke/LambdaMetafactory", "java/lang/invoke/StringConcatFactory"}


def level(text):
    return int(float(text or 1))


def since(owner, member):
    """The version that brought a member, looked up in the class and in what it is based on."""
    c = api.get(owner)
    if c is None:
        return None
    first = level(c.get("since"))
    found = [max(first, level(m.get("since"))) for m in c if m.tag in ("method", "field") and m.get("name") == member]
    found += [max(first, s) for b in c if b.tag in ("extends", "implements") for s in [since(b.get("name"), member)] if s]
    return min(found, default=None)


listings = {f: subprocess.check_output(["javap", "-v", "-p", str(f)], text=True) for f in classes.rglob("*.class")}
# Calls on the app's own classes can mean something of the Android class below.
below = dict(re.findall(r"this_class: #\d+\s+// (\S+)\n\s+super_class: #\d+\s+// (\S+)", "\n".join(listings.values())))
bad, seen, unknown = set(), 0, set()
for file, code in listings.items():
    for kind, owner, name, sort in re.findall(r"= (Methodref|InterfaceMethodref|Fieldref)\s+\S+\s+// ([\w/$]+)\.\"?([\w<>$]+)\"?:(\S+)", code):
        own = owner in below
        while owner in below:
            owner = below[owner]
        if owner in REPLACED:
            continue
        there = since(owner, name + sort if kind != "Fieldref" else name)
        seen += there is not None
        if there is None and not own:
            unknown.add(f"{file.stem}: {owner}.{name}{sort} is not in the list of Android")
        if there and there > least:
            bad.add(f"{file.stem}: {owner}.{name} needs API {there}")
print(f"{seen} Android calls checked", *sorted(bad | unknown), sep="\n")
sys.exit(bool(bad) or not seen)
