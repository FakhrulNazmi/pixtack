"""Regenerate the third-party notices for every crate shipped in the Windows build:

- THIRD-PARTY.md: a readable summary (name, version, licence, source).
- THIRD-PARTY-LICENSES.txt: the full licence texts and copyright notices, which
  MIT, BSD, Apache-2.0 and the like require to travel with the exe.

Run from the repository root:  python scripts/third_party.py
The texts come from each crate's downloaded source (Cargo's registry folder). The
output is deterministic, so CI can check that the committed files are up to date.
"""
import collections
import json
import os
import re
import subprocess

meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1",
     "--filter-platform", "x86_64-pc-windows-msvc"],
    capture_output=True, check=True, text=True).stdout)

packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
root = meta["resolve"]["root"]

# Walk normal (shipped) dependencies only; build and dev deps aren't in the exe.
seen, todo = set(), [root]
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    for d in nodes[i]["deps"]:
        if any(k["kind"] is None for k in d["dep_kinds"]):
            todo.append(d["pkg"])
seen.discard(root)
crates = sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"]))

BOOTSTRAP_MIT = """The MIT License (MIT)

Copyright (c) 2019-2024 The Bootstrap Authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE."""

# ---------------------------------------------------------------- licence files

LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense)", re.I)
# Font licences inside epaint_default_fonts' `fonts/` folder.
FONT_FILES = ["OFL.txt", "UFL.txt", "Hack-Regular.txt", "emoji-icon-font-mit-license.txt"]


def read_text(path):
    raw = open(path, "rb").read()
    text = raw.decode("utf-8", errors="replace").lstrip("﻿")
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    return "\n".join(line.rstrip() for line in text.split("\n")).strip("\n")


def licence_files(p):
    """(relative name, text) of the licence files a crate ships, sorted by name."""
    d = os.path.dirname(p["manifest_path"])
    names = sorted(f for f in os.listdir(d)
                   if LICENCE_FILE.match(f) and os.path.isfile(os.path.join(d, f)))
    found = [(f, read_text(os.path.join(d, f))) for f in names]
    if p["name"] == "epaint_default_fonts":
        found += [(f"fonts/{f}", read_text(os.path.join(d, "fonts", f)))
                  for f in FONT_FILES if os.path.isfile(os.path.join(d, "fonts", f))]
    return [(f, t) for f, t in found if t.strip()]


files = {p["id"]: licence_files(p) for p in crates}

# --------------------------------------------- standard texts, for crates without

COPYRIGHT_LINE = re.compile(r"^\s*(copyright|\(c\))\b.*$", re.I | re.M)


def normal(text):
    return " ".join(text.split())


def spdx_of(name, single_licence):
    """Which licence a file holds, from its name or (single-licence crates) the crate."""
    n = name.upper()
    if "APACHE" in n:
        return "Apache-2.0"
    if "MIT" in n:
        return "MIT"
    if "BOOST" in n or "BSL" in n or n.startswith("LICENSE_1_0"):
        return "BSL-1.0"
    return single_licence


# The most common text of each licence among the crates that do ship one.
# MIT texts differ only in the copyright line, so it is left out when comparing.
candidates = collections.defaultdict(collections.Counter)
for p in crates:
    lic = p.get("license") or ""
    single = lic if re.fullmatch(r"[A-Za-z0-9.\-]+", lic) else None
    plain = [(f, t) for f, t in files[p["id"]] if not f.upper().startswith(("NOTICE", "COPYRIGHT"))]
    for f, t in plain:
        spdx = spdx_of(f, single if len(plain) == 1 else None)
        if spdx:
            body = COPYRIGHT_LINE.sub("", t).strip("\n") if spdx == "MIT" else t
            candidates[spdx][body] += 1
standard = {spdx: c.most_common(1)[0][0] for spdx, c in candidates.items()}

PREFERRED = ["Apache-2.0", "MIT", "BSL-1.0", "Zlib", "ISC", "BSD-3-Clause", "BSD-2-Clause"]


def chosen_licences(expr):
    """The licences a crate is used under: one option of each OR, all of an AND."""
    expr = expr.replace("/", " OR ")
    parts = [s.strip(" ()") for s in re.split(r"\bAND\b", expr)]
    out = []
    for part in parts:
        options = [o.strip(" ()") for o in re.split(r"\bOR\b", part)]
        options.sort(key=lambda o: PREFERRED.index(o) if o in PREFERRED else len(PREFERRED))
        out.append(options[0])
    return out


fallbacks = []  # crates given a standard text, printed for checking by hand


def fallback_texts(p):
    lic = p.get("license") or ""
    authors = ", ".join(a.split(" <")[0] for a in p.get("authors") or []) or "the authors"
    out = []
    for spdx in chosen_licences(lic):
        if spdx == "CC0-1.0":
            out.append((spdx, "CC0-1.0: dedicated to the public domain; no notice is required."))
        elif spdx in standard:
            # The copyright line on its own, so the long text itself is printed once.
            out.append(("copyright", f"Copyright (c) {authors}"))
            out.append((spdx, standard[spdx]))
        elif spdx.startswith("LicenseRef-") or spdx == "OFL-1.1":
            continue  # shipped as files (the fonts)
        else:
            raise SystemExit(f"no standard text for {spdx} ({p['name']}): add it by hand")
    fallbacks.append(f"{p['name']} {p['version']}: "
                     f"{', '.join(s for s, _ in out if s != 'copyright')}")
    return out

# ---------------------------------------------------------- THIRD-PARTY-LICENSES

# Notices a licence asks for that aren't in the crate's files.
NOTES = {
    # The IJG licence: binaries must state this in their documentation.
    "jpeg-encoder": "This software is based in part on the work of the Independent JPEG Group.",
}

RULE = "=" * 78
lic_out = [
    "Third-party licences for Pixtack",
    "",
    "Pixtack is licensed under the GNU General Public License v3.0 or later (LICENSE).",
    "It includes the open-source software below. Each is listed with its licence and",
    "the licence texts and copyright notices it ships. Where a crate offers a choice",
    "of licences, Pixtack uses it under the one shown. A text that is identical to one",
    "printed earlier is not repeated; the entry says where to find it.",
    "",
    "Generated by scripts/third_party.py from cargo metadata (Windows build).",
    "",
    RULE,
    "Bootstrap Icons: \"pin-angle-fill\" (app icon and Pin button, redrawn in src/icon.rs)",
    "https://icons.getbootstrap.com",
    RULE,
    "",
    BOOTSTRAP_MIT,
    "",
]
printed = {}  # normal(text) -> "crate version, file"
for p in crates:
    shipped = files[p["id"]]
    lic = p.get("license") or "see crate"
    lic_out += [RULE, f"{p['name']} {p['version']}  ({lic})"]
    if p.get("repository"):
        lic_out.append(p["repository"])
    lic_out += [RULE, ""]
    texts = shipped
    # NOTICE files and the fonts' licences don't cover the crate's own code.
    if not any(not f.upper().startswith(("NOTICE", "COPYRIGHT", "FONTS/")) for f, _ in shipped):
        texts = shipped + [
            ("copyright (from Cargo.toml authors)" if s == "copyright" else
             f"standard {s} text (the crate ships no licence file)", t)
            for s, t in fallback_texts(p)]
    if p["name"] in NOTES:
        lic_out += [NOTES[p["name"]], ""]
    for f, t in texts:
        key = normal(t)
        if f.startswith("copyright"):
            lic_out += [t, ""]
            continue
        where = f"{p['name']} {p['version']}, {f}"
        if key in printed:
            lic_out += [f"--- {f}: same text as {printed[key]}", ""]
        else:
            printed[key] = where
            lic_out += [f"--- {f}", "", t, ""]

open("THIRD-PARTY-LICENSES.txt", "w", encoding="utf-8", newline="\n").write(
    "\n".join(lic_out).rstrip("\n") + "\n")

# ------------------------------------------------------------- THIRD-PARTY.md

out = [
    "# Third-party software",
    "",
    "Pixtack is licensed under the GNU General Public License v3.0 or later (see",
    "[LICENSE](LICENSE)). It is built from the open-source Rust crates below, each under",
    "its own licence, all of which are compatible with the GPL-3.0. Where a crate offers",
    "a choice of licences, Pixtack uses it under any one of them. The full licence texts",
    "and copyright notices are in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt),",
    "which comes with every download.",
    "",
    "## Fonts",
    "",
    "The user interface (egui, via the `epaint_default_fonts` crate) embeds these fonts.",
    "They are separate works and stay under their own licences:",
    "",
    "- **Hack**: MIT licence and Bitstream Vera licence",
    "- **Ubuntu Light**: Ubuntu Font Licence 1.0",
    "- **Noto Emoji**: SIL Open Font License 1.1",
    "- **emoji-icon-font**: SIL Open Font License 1.1 / MIT",
    "",
    "## JPEG",
    "",
    "Saving JPG files uses the `jpeg-encoder` crate, which is partly under the IJG licence:",
    "this software is based in part on the work of the Independent JPEG Group.",
    "",
    "## Icons",
    "",
    "The app icon and the Pin button use the \"pin-angle-fill\" icon from",
    "[Bootstrap Icons](https://icons.getbootstrap.com) (redrawn in `src/icon.rs`):",
    "",
    "```",
    BOOTSTRAP_MIT,
    "```",
    "",
    f"## Rust crates ({len(crates)})",
    "",
    "Generated by `scripts/third_party.py` from `cargo metadata` (Windows build).",
    "",
    "| Crate | Version | Licence | Source |",
    "|---|---|---|---|",
]
for p in crates:
    out.append(f"| {p['name']} | {p['version']} | {p.get('license') or 'see crate'} "
               f"| {p.get('repository') or ''} |")
open("THIRD-PARTY.md", "w", encoding="utf-8", newline="\n").write("\n".join(out) + "\n")

print(f"wrote THIRD-PARTY.md and THIRD-PARTY-LICENSES.txt ({len(crates)} crates, "
      f"{len(printed)} distinct texts)")
if fallbacks:
    print(f"{len(fallbacks)} crates ship no licence file; given the standard text:")
    for f in fallbacks:
        print("  " + f)
