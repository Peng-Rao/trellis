#!/usr/bin/env python3
"""Rewrites the list of Rust crates in assets/THIRD_PARTY_NOTICES.txt.

    python3 script/notices.py

Run it after Cargo.lock changes. It lists the crates that the release builds
link, and copies the licence texts they ask for out of the crates themselves.
Everything above MARKER is kept by hand: fonts, embedded data, Rune and the
Rust standard library. Needs only Python 3.9 and cargo.

It stops with an error, and writes nothing, when a crate has no licence text or
brings one it doesn't know. Add the case to BORROWED or COVERED below.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOTICES = ROOT / "assets" / "THIRD_PARTY_NOTICES.txt"
MARKER = "The crates, and the licence Trellis uses each one under:\n"

# What .github/workflows/release.yml builds.
TARGETS = ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]

# Rune's own crates share one licence, which has a section of its own.
RUNE = "git+https://github.com/anomalyco/rune"

# A phrase that tells each licence's text, in order of preference for crates
# that offer a choice. Apache-2.0 comes first because one copy of its text
# serves every crate; the others need each crate's own copyright line.
LICENSES = {
    "Apache-2.0": "apache license version 2 0 january 2004",
    "MIT": "permission is hereby granted free of charge to any person obtaining a copy of this software",
    "BSD-3-Clause": "redistribution and use in source and binary forms",
    "ISC": "permission to use copy modify and or distribute this software for any purpose",
    "Zlib": "this software is provided as is without any express or implied warranty",
    "Unicode-3.0": "unicode license v3",
    "Unicode-DFS-2016": "unicode inc license agreement data files and software",
    "MPL-2.0": "mozilla public license version 2 0",
    "CDLA-Permissive-2.0": "community data license agreement permissive version 2 0",
    "Unlicense": "this is free and unencumbered software released into the public domain",
    "0BSD": "permission to use copy modify and or distribute this software for any purpose",
}

# Crates published without their licence text: the crate from the same
# repository that has it.
BORROWED = {"alloc-stdlib": "alloc-no-stdlib"}

# Licence files inside crates that the list leaves out, and why.
COVERED = {
    ("hayro-cmap", "assets/LICENSE.txt"): "Adobe's, in a section of its own",
    ("hayro-font", "assets/LICENSE_FOXIT"): "the Foxit fonts', in a section of its own",
    ("hayro-interpret", "assets/CGATS_LICENSE.txt"): "CC0, asks for no notice",
    ("hayro-jpeg2000", "assets/LICENSE.txt"): "CC0, asks for no notice",
    ("libsqlite3-sys", "sqlcipher/LICENSE"): "SQLCipher is not compiled",
    ("ring", "src/polyfill/once_cell/LICENSE-APACHE"): "used under Apache-2.0",
    ("ring", "src/polyfill/once_cell/LICENSE-MIT"): "used under Apache-2.0",
}

LICENSE_FILE = re.compile(r"licen[sc]e|copying|copyright|notice", re.I)
RULE = "-" * 78


def cargo(*args):
    return subprocess.run(
        ["cargo", *args, "--locked"], cwd=ROOT, check=True, text=True, stdout=subprocess.PIPE
    ).stdout


def plain(text):
    """The words of a text, to compare it whatever its wrapping and quotes."""
    return " ".join(re.findall(r"[a-z0-9]+", text.lower()))


def linked():
    """(name, version) of each crate whose code is in a release build. Build
    scripts and procedural macros run while compiling and are not."""
    found = set()
    for target in TARGETS:
        tree = cargo(
            "tree", "-p", "trellis-app", "-p", "trellis-cli", "--target", target,
            "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}",
        )  # fmt: skip
        for line in filter(None, tree.splitlines()):
            name, version = line.split()[:2]
            found.add((name, version.removeprefix("v")))
    return found


def choices(expression):
    """An SPDX expression as the licences that all apply, each a list of
    alternatives: `(MIT OR Apache-2.0) AND ISC` is [[MIT, Apache-2.0], [ISC]]."""
    return [
        [name.strip() for name in re.split(r" OR |/", part.strip(" ()"))]
        for part in expression.split(" AND ")
    ]


def texts(package):
    """The licence files of a crate, by path inside it."""
    folder = Path(package["manifest_path"]).parent
    return {
        path.relative_to(folder).as_posix(): path.read_text("utf-8").strip("\n")
        for path in sorted(folder.rglob("*"))
        if path.is_file()
        and LICENSE_FILE.search(path.name)
        and path.suffix not in {".rs", ".py", ".c", ".h"}
    }


def main():
    packages = {
        (p["name"], p["version"]): p
        for p in json.loads(cargo("metadata", "--format-version", "1"))["packages"]
    }
    crates = [
        packages[key]
        for key in sorted(linked())
        if packages[key]["source"] and not packages[key]["source"].startswith(RUNE)
    ]
    by_name = {p["name"]: p for p in crates}

    problems, rows = [], []
    apache = None
    # Licence texts other than Apache's, each with the crates it came with.
    groups = {}

    def add(licence, text, crate):
        groups.setdefault((licence, plain(text)), (text, []))[1].append(crate)

    for package in crates:
        name = package["name"]
        crate = f"{name} {package['version']}"
        own = texts(package)
        top = {path: text for path, text in own.items() if "/" not in path}
        if not top and name in BORROWED:
            top = texts(by_name[BORROWED[name]])

        used, offered = [], set()
        for alternatives in choices(package["license"] or ""):
            offered.update(alternatives)
            for licence, phrase in LICENSES.items():
                if licence not in alternatives:
                    continue
                text = next((t for t in top.values() if phrase in plain(t)), None)
                if licence == "Apache-2.0":
                    # The shortest wrapped copy is the licence without additions.
                    if text and "END OF TERMS AND CONDITIONS" in text:
                        wrapped = max(map(len, text.splitlines())) <= 80
                        if wrapped and (apache is None or len(text) < len(apache)):
                            apache = text
                elif text:
                    add(licence, text, crate)
                else:
                    continue
                used.append(licence)
                break
            else:
                problems.append(f"{crate}: no text for {' or '.join(alternatives)}")
        rows.append((crate, " and ".join(used), package["repository"] or ""))

        # Notices for code or data that the crate took from somewhere else.
        for path, text in own.items():
            if (name, path) in COVERED:
                continue
            known = [l for l, phrase in LICENSES.items() if phrase in plain(text)]
            # A top-level file with no licence in it only names the others.
            if "/" not in path and (not known and len(text) < 800 or offered.intersection(known)):
                continue
            if "/" in path and (known or "licenses/LICENSE-2.0" in text):
                add(known[0] if known else "Apache-2.0", text, f"{crate} ({path})")
            else:
                problems.append(f"{crate}: don't know what {path} is")

    if problems or apache is None:
        sys.exit("\n".join(problems) or "no copy of the Apache License found")

    width = [max(len(row[i]) for row in rows) for i in (0, 1)]
    out = [MARKER]
    out += [f"  {c:<{width[0]}}  {l:<{width[1]}}  {url}".rstrip() for c, l, url in rows]
    out += ["", "", RULE, "Apache License 2.0", "For every part used under Apache-2.0", RULE, "", apache]
    order = list(LICENSES)
    for (licence, _), (text, names) in sorted(
        groups.items(), key=lambda g: (order.index(g[0][0]), g[1][1][0])
    ):
        out += ["", "", RULE, licence, *(f"For {name}" for name in names), RULE, "", text]

    kept, found, _ = NOTICES.read_text("utf-8").partition(MARKER)
    if not found:
        sys.exit(f"{NOTICES.name} has no line {MARKER.strip()!r}")
    NOTICES.write_bytes((kept + "\n".join(out) + "\n").encode("utf-8"))
    print(f"{len(rows)} crates, {len(groups) + 1} licence texts")


if __name__ == "__main__":
    main()
