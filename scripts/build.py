"""Checks Inline, and builds its installer.

    python scripts/build.py check        format, strict Clippy, every test
    python scripts/build.py package      dist/: the setup, a portable zip and latest.json

Needs Python 3.12 or newer and Rust. Tests run in folders of their own under %TEMP%\\inline-dev, so they never touch
your vault or settings.
"""
import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
RUNS = Path(tempfile.gettempdir()).resolve() / "inline-dev" / "runs"
QUIET = {"creationflags": getattr(subprocess, "CREATE_NO_WINDOW", 0)}

# Into a file Windows would pick an old code page, and a failing test can print anything.
for out in (sys.stdout, sys.stderr):
    out.reconfigure(encoding="utf8", errors="replace")


def run_step(name, args, env=None):
    r = subprocess.run(args, cwd=REPO, env=env, capture_output=True, text=True, encoding="utf8", errors="replace", **QUIET)
    print(f"{name}: {'OK' if r.returncode == 0 else 'FAILED'}", flush=True)
    if r.returncode:
        print((r.stdout + r.stderr)[-4000:])
    return r.returncode == 0


def own_folders(name):
    """Inline's folders for one test binary, away from yours and from every other binary's."""
    own = RUNS / name
    (own / "tmp").mkdir(parents=True, exist_ok=True)
    return {"INLINE_VAULT": str(own / "vault"), "INLINE_SETTINGS": str(own / "settings.toml"),
            "INLINE_THUMBS": str(own / "thumbs"), "INLINE_CACHE": str(own / "cache"),
            "INLINE_RECORDINGS": str(own / "recordings"), "INLINE_MUTED": "1",
            "TMP": str(own / "tmp"), "TEMP": str(own / "tmp")}


def check():
    """Format, strict Clippy and every test binary, four at a time."""
    ok = run_step("format", ["cargo", "fmt", "--all", "--", "--check"])
    ok &= run_step("clippy", ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])
    build = subprocess.run(["cargo", "test", "--workspace", "--no-run", "--message-format=json"],
                           cwd=REPO, capture_output=True, text=True, encoding="utf8", **QUIET)
    tests = []
    for line in build.stdout.splitlines():
        d = json.loads(line) if line.startswith("{") else {}
        if d.get("executable") and d.get("profile", {}).get("test"):
            tests.append((Path(d["executable"]), Path(d["manifest_path"]).parent))
        elif d.get("reason") == "compiler-message" and d["message"]["level"] == "error":
            print(d["message"]["rendered"])
    if build.returncode:
        raise SystemExit("The tests didn't build.\n" + build.stderr[-2000:])

    def one(test):
        exe, crate = test
        env = {k: v for k, v in os.environ.items() if k != "INLINE_AGENT"}
        r = subprocess.run([str(exe)], cwd=crate, capture_output=True, text=True, encoding="utf8", errors="replace",
                           env=env | own_folders("test-" + exe.stem) | {"CARGO_MANIFEST_DIR": str(crate)}, **QUIET)
        return exe.stem, r.returncode, r.stdout + r.stderr

    passed = failed = 0
    with ThreadPoolExecutor(4) as pool:
        for name, code, said in pool.map(one, tests):
            for line in said.splitlines():
                if line.startswith("test result"):
                    words = line.replace(";", "").replace(".", "").split()
                    passed += int(words[words.index("passed") - 1])
                    failed += int(words[words.index("failed") - 1])
            if code:
                ok = False
                print(f"--- {name} failed\n{said[-3000:]}")
    print(f"tests: {passed} passed, {failed} failed, {len(tests)} binaries")
    raise SystemExit(0 if ok else 1)


def payload_bytes(version, files):
    """Inline's files as Inline-Setup.exe carries them (inline-core install.rs, split_setup)."""
    made = bytearray()
    for name, data in [("version.txt", version.encode())] + files:
        made += struct.pack("<I", len(name.encode())) + name.encode()
        made += struct.pack("<Q", len(data)) + data
    return bytes(made) + struct.pack("<Q", len(made)) + b"INLPAY01"


def stand_alone():
    """The environment for programs that go to other people.

    Microsoft's C library goes in them: a new Windows doesn't have the file for it, and then nothing starts. And
    Rust writes the folder each library was built in into a program, and so do a few written in C. This takes
    yours out of it."""
    cargo = os.environ.get("CARGO_HOME") or Path.home() / ".cargo"
    flags = [f"--remap-path-prefix={Path.home()}=home", f"--remap-path-prefix={cargo}=cargo",
             f"--remap-path-prefix={REPO}=inline", "-Ctarget-feature=+crt-static"]
    # In quotes, since a home folder can have a space in it.
    c = f"{os.environ.get('CFLAGS', '')} '/d1trimfile:{Path.home()}\\'".strip()
    return os.environ | {"CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags), "CFLAGS": c, "CC_SHELL_ESCAPED_FLAGS": "1"}


def needs(data):
    """The files a program can't start without, from its import table."""
    pe, = struct.unpack_from("<I", data, 60)
    count, = struct.unpack_from("<H", data, pe + 6)
    head, = struct.unpack_from("<H", data, pe + 20)
    parts = [struct.unpack_from("<IIII", data, pe + 24 + head + 40 * i + 8) for i in range(count)]
    at = lambda rva: next(rva - va + raw for size, va, held, raw in parts if va <= rva < va + max(size, held))
    row = at(struct.unpack_from("<I", data, pe + 24 + 112 + 8)[0])
    found = []
    while name := struct.unpack_from("<I", data, row + 12)[0]:
        found.append(data[at(name):data.index(b"\0", at(name))].decode())
        row += 20
    return found


def not_everywhere(data):
    """What a program needs that some Windows doesn't have: Microsoft's C library, and the video parts."""
    return [n for n in needs(data) if n.lower().startswith(("vcruntime", "msvcp", "api-ms-win-crt", "ucrtbase", "mf"))]


def names_you(data):
    """Whether a built program still says where your own folder is."""
    home = str(Path.home())
    ways = [home, home.replace("\\", "/"), home.replace("\\", "\\\\")]
    low = data.lower()
    return any(w.lower().encode(e) in low for w in ways for e in ("utf8", "utf-16-le"))


def package(out=None):
    """Builds release programs and makes dist/: the setup, a portable zip and latest.json."""
    out = Path(out or REPO / "dist")
    if not run_step("build", ["cargo", "build", "--release", "--locked", "-p", "inline-app", "-p", "inl", "-p", "inline-setup"],
                    stand_alone()):
        raise SystemExit(1)
    version = next(line.split('"')[1] for line in (REPO / "Cargo.toml").read_text(encoding="utf8").splitlines()
                   if line.startswith("version = "))
    rel, fonts = REPO / "target/release", REPO / "crates/inline-ui/assets/fonts"
    programs = {n: (rel / n).read_bytes() for n in ("inline-app.exe", "inl.exe", "inline-setup.exe")}
    if told := [n for n, data in programs.items() if names_you(data)]:
        raise SystemExit(f"{', '.join(told)} would tell everyone your Windows user name; nothing was packaged.")
    if missing := {n: m for n, data in programs.items() if (m := not_everywhere(data))}:
        raise SystemExit(f"These wouldn't start on every Windows; nothing was packaged: {missing}")
    files = [
        ("Inline.exe", programs["inline-app.exe"]),
        ("inl.exe", programs["inl.exe"]),
        ("LICENSE.txt", (REPO / "LICENSE").read_bytes()),
        ("THIRD-PARTY.txt", (REPO / "THIRD-PARTY.txt").read_bytes()),
        ("OFL-Geist.txt", (fonts / "OFL-Geist.txt").read_bytes()),
        ("FONTS-board.txt", (fonts / "FONTS-board.txt").read_bytes()),
    ]
    out.mkdir(parents=True, exist_ok=True)
    setup = out / f"Inline-Setup-{version}.exe"
    setup.write_bytes(programs["inline-setup.exe"] + payload_bytes(version, files))
    portable = out / f"Inline-{version}-portable.zip"
    with zipfile.ZipFile(portable, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in files:
            z.writestr(f"Inline/{name}", data)
        z.writestr("Inline/portable", "This copy keeps its settings and vault in this folder.\n")
    sha = hashlib.sha256(setup.read_bytes()).hexdigest()
    (out / "latest.json").write_text(json.dumps(
        {"version": version, "setup": setup.name, "sha256": sha}, indent=2) + "\n", encoding="utf8")
    # What names the functions in a crash.log from this version. Not for users.
    keep = out / "symbols" / version
    shutil.rmtree(keep, ignore_errors=True)
    keep.mkdir(parents=True)
    shutil.copy(rel / "inline-app.exe", keep / "Inline.exe")
    shutil.copy(rel / "inline_app.pdb", keep / "inline_app.pdb")
    for f in (setup, portable, out / "latest.json"):
        print(f"{f}  {f.stat().st_size // 1024} KB")
    return out, version


if __name__ == "__main__":
    what = {"check": check, "package": package}.get(" ".join(sys.argv[1:]))
    if not what:
        raise SystemExit(__doc__)
    what()
