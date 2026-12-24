"""Writes THIRD-PARTY.txt: every library in Inline's programs, with its licence. Run it when Cargo.lock changes.

    python scripts/licences.py
"""
import json
import re
import subprocess
from collections import defaultdict
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"],
    cwd=REPO, capture_output=True, check=True).stdout)
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
packages = {p["id"]: p for p in meta["packages"]}

# From the three programs along what goes into them: not what only tests or build scripts use.
todo = [p["id"] for p in meta["packages"] if p["name"] in ("inline-app", "inl", "inline-setup")]
used = set()
while todo:
    at = todo.pop()
    if at in used:
        continue
    used.add(at)
    todo += [d["pkg"] for d in nodes[at]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

lines, texts, missing = [], defaultdict(list), []
for p in sorted((packages[i] for i in used), key=lambda p: (p["name"], p["version"])):
    home = Path(p["manifest_path"]).parent
    if home.is_relative_to(REPO / "crates"):
        continue
    name = f"{p['name']} {p['version']}"
    lines.append(f"{name}: {p['license'] or 'see its text below'}  {p['repository'] or ''}".rstrip())
    own = [f for f in sorted(home.iterdir()) if f.is_file() and re.match(r"(licen[sc]e|copying|notice|unlicense)", f.name, re.I)]
    if not own:
        missing.append(name)
    for f in own:
        text = "\n".join(x.rstrip() for x in f.read_text(encoding="utf8", errors="replace").strip().splitlines())
        texts[text].append(name)

out = ["Inline is free software under the GNU General Public License, version 3 or later (LICENSE).",
       "It's built with the libraries below. Each keeps its own licence. The fonts' licences are in OFL-Geist.txt and",
       "FONTS-board.txt; the brand marks' are at the end.", "", *lines, ""]
if missing:
    out += ["These came without a licence file of their own; the licence named above applies, and their makers are at the",
            "address beside it: " + ", ".join(missing) + ".", ""]
for text, names in sorted(texts.items(), key=lambda t: (-len(t[1]), t[1][0])):
    out += ["=" * 100, ", ".join(dict.fromkeys(names)), "", text, ""]
marks = (REPO / "crates/inline-ui/assets/brands/LICENCES.txt").read_text(encoding="utf8").strip()
out += ["=" * 100, "Brand marks", "", marks, ""]
(REPO / "THIRD-PARTY.txt").write_text("\n".join(out), encoding="utf8", newline="\n")
print(f"{len(lines)} libraries, {len(texts)} licence texts, {len(missing)} without a file of their own")
