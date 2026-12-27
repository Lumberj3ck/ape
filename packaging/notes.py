#!/usr/bin/env python3
"""Prints the notes of a release from CHANGELOG.md: notes.py VERSION"""
import pathlib
import re
import sys

version = sys.argv[1]
text = (pathlib.Path(__file__).resolve().parent.parent / "CHANGELOG.md").read_text("utf-8")
notes = re.search(rf"^## {re.escape(version)}\n(.*?)(?=^## |\Z)", text, re.M | re.S)[1].strip()
# GitHub shows every line break of release notes.
print(re.sub(r"(?<!\n)\n(?!\n|- )\s*", " ", notes))
print(f"""
| | |
|--|--|
| Debian, Ubuntu, Mint | `ape-{version}-linux-x86_64.deb` |
| Other Linux systems with glibc 2.35 or newer | `ape-{version}-linux-x86_64.tar.gz` |
| Android 11 or newer | `ape-{version}-android-arm64.apk` |
| iPhones with iOS 16 or newer | `ape-{version}-ios-unsigned.ipa`, [how to install it](https://github.com/Lumberj3ck/ape/blob/master/docs/iphone.md) |""")
