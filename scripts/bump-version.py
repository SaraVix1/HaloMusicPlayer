#!/usr/bin/env python3
"""Bump the app version everywhere it is declared.

    python3 scripts/bump-version.py          # 0.1.0 -> 0.1.1 (patch)
    python3 scripts/bump-version.py 0.2.0    # set an explicit version
    python3 scripts/bump-version.py --after 0.1.8
        # the version after a release: 0.1.9, unless the current version is
        # already past 0.1.8 (then it changes nothing and prints nothing)
    python3 scripts/bump-version.py --after 0.1.8 --released-changelog FILE
        # the same, where FILE is CHANGELOG.md as it was released (from the
        # v0.1.8 tag): bullets under `## 0.1.8` here that the release didn't
        # have (a PR landed here while the release built) move under the new
        # version, and
        # `## 0.1.8` becomes the released text

The version lives once in the root Cargo.toml (`[workspace.package]`); the
workspace crates with `version.workspace = true` inherit it, and their entries
in Cargo.lock are updated to match. CHANGELOG.md gets an empty `## <version>`
heading on top for the new version's notes, unless it has one. Edits are plain
text replacements so each file keeps its formatting. Prints the new version on
stdout.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+$")
WS_RE = re.compile(r'(\[workspace\.package\][^\[]*?\nversion\s*=\s*")([^"]+)(")', re.S)


def current() -> str:
    m = WS_RE.search((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    if not m:
        sys.exit("version not found in [workspace.package] of Cargo.toml")
    return m.group(2)


def patch_bump(v: str) -> str:
    if not VERSION_RE.match(v):
        sys.exit(f'current version "{v}" is not major.minor.patch')
    major, minor, patch = v.split(".")
    return f"{major}.{minor}.{int(patch) + 1}"


def parse(v: str) -> tuple[int, ...]:
    if not VERSION_RE.match(v):
        sys.exit(f'"{v}" is not major.minor.patch')
    return tuple(int(x) for x in v.split("."))


def workspace_crates() -> list[str]:
    """The crates that inherit the version, read from their Cargo.toml."""
    names = []
    for manifest in sorted((ROOT / "crates").glob("*/Cargo.toml")):
        text = manifest.read_text(encoding="utf-8")
        name = re.search(r'^name\s*=\s*"([^"]+)"', text, re.M)
        if name and re.search(r"^version\.workspace\s*=\s*true", text, re.M):
            names.append(name.group(1))
    return names


def add_changelog_heading(version: str) -> None:
    """Put `## <version>` above the newest section of CHANGELOG.md, if missing."""
    changelog = ROOT / "CHANGELOG.md"
    if not changelog.exists():
        return
    text = changelog.read_text(encoding="utf-8")
    if re.search(r"^## v?" + re.escape(version) + r"(?:\s|$)", text, re.M):
        return
    m = re.search(r"^## ", text, re.M)
    at = m.start() if m else len(text)
    changelog.write_text(text[:at] + f"## {version}\n\n" + text[at:], encoding="utf-8")


def sections(text: str) -> list[list[str]]:
    """Split a changelog into [preamble, section, section, …], each a list of
    lines; a section's first line is its `## ` heading."""
    out: list[list[str]] = [[]]
    for line in text.split("\n"):
        if line.startswith("## "):
            out.append([])
        out[-1].append(line)
    return out


def find(secs: list[list[str]], version: str) -> int | None:
    heading = re.compile(r"^## v?" + re.escape(version) + r"(?:\s.*)?$")
    for i, sec in enumerate(secs[1:], 1):
        if heading.match(sec[0].rstrip()):
            return i
    return None


def carry_unreleased(released: str, nxt: str, released_text: str) -> None:
    """Move the bullets under `## <released>` that the release didn't have to
    `## <nxt>` (keeping their `### ` subheading), and make `## <released>` the
    released text."""
    changelog = ROOT / "CHANGELOG.md"
    if not changelog.exists():
        return
    secs = sections(changelog.read_text(encoding="utf-8"))
    rel_secs = sections(released_text)
    here, there, new = find(secs, released), find(rel_secs, released), find(secs, nxt)
    if here is None or there is None or new is None:
        return
    shipped = {line.strip() for line in rel_secs[there][1:] if line.strip()}
    groups: dict[str, list[str]] = {}
    sub = ""
    for line in secs[here][1:]:
        if line.startswith("### "):
            sub = line.strip()
        elif line.strip() and line.strip() not in shipped:
            groups.setdefault(sub, []).append(line)
    if not groups:
        return

    body = [line for line in secs[new][1:] if line.strip()]
    for sub, lines in groups.items():
        if body:
            body.append("")
        if sub:
            body.append(sub)
        body.extend(lines)
        for line in lines:
            print(f"moved to {nxt}: {line.strip()}", file=sys.stderr)
    secs[new] = [secs[new][0], ""] + body + [""]
    released_sec = rel_secs[there]
    if released_sec[-1].strip():
        released_sec = released_sec + [""]
    secs[here] = released_sec
    changelog.write_text("\n".join("\n".join(s) for s in secs if s), encoding="utf-8")


def main() -> None:
    args = sys.argv[1:]
    released_text = None
    if "--released-changelog" in args:
        i = args.index("--released-changelog")
        if i + 1 >= len(args):
            sys.exit("usage: --released-changelog <file>")
        released_text = Path(args[i + 1]).read_text(encoding="utf-8")
        del args[i : i + 2]
    released = None
    if args[:1] == ["--after"]:
        if len(args) != 2:
            sys.exit("usage: bump-version.py --after <released version> [--released-changelog <file>]")
        released = args[1].removeprefix("v")
        if parse(current()) > parse(released):
            return  # already past the release (bumped by hand)
        nxt = patch_bump(released)
    else:
        nxt = args[0] if args else patch_bump(current())
    if not VERSION_RE.match(nxt):
        sys.exit(f'"{nxt}" is not major.minor.patch')

    cargo = ROOT / "Cargo.toml"
    text = cargo.read_text(encoding="utf-8")
    cargo.write_text(WS_RE.sub(lambda m: m.group(1) + nxt + m.group(3), text, count=1), encoding="utf-8")

    lock = ROOT / "Cargo.lock"
    text = lock.read_text(encoding="utf-8")
    for name in workspace_crates():
        pat = re.compile(r'(\[\[package\]\]\r?\nname = "' + re.escape(name) + r'"\r?\nversion = ")[^"]+(")')
        if not pat.search(text):
            sys.exit(f"{name} not found in Cargo.lock")
        text = pat.sub(lambda m: m.group(1) + nxt + m.group(2), text, count=1)
    lock.write_text(text, encoding="utf-8")

    add_changelog_heading(nxt)
    if released and released_text is not None:
        carry_unreleased(released, nxt, released_text)
    print(nxt)


if __name__ == "__main__":
    main()
