#!/usr/bin/env python3
"""Print a version's release notes from CHANGELOG.md.

    python3 scripts/release-notes.py           # notes for the version in Cargo.toml
    python3 scripts/release-notes.py 0.1.8     # notes for 0.1.8 (a leading v is fine)
    python3 scripts/release-notes.py --check   # only check they exist

A version's notes are the lines under its `## <version>` heading, up to the next
`## ` heading. HTML comments don't count. Exits with an error when the heading is
missing or has no notes: release.yml needs them for every stable release, and
release-stable.yml checks them before it moves main.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CHANGELOG = ROOT / "CHANGELOG.md"
WS_RE = re.compile(r'\[workspace\.package\][^\[]*?\nversion\s*=\s*"([^"]+)"', re.S)


def current() -> str:
    m = WS_RE.search((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    if not m:
        sys.exit("version not found in [workspace.package] of Cargo.toml")
    return m.group(1)


def notes(version: str) -> str | None:
    """The notes under `## <version>`, or None when there is no such heading."""
    text = CHANGELOG.read_text(encoding="utf-8") if CHANGELOG.exists() else ""
    heading = re.compile(r"^## v?" + re.escape(version) + r"(?:\s.*)?$")
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if heading.match(line.rstrip()):
            body = []
            for line in lines[i + 1 :]:
                if line.startswith("## "):
                    break
                body.append(line)
            text = re.sub(r"<!--.*?-->", "", "\n".join(body), flags=re.S)
            return text.strip()
    return None


def main() -> None:
    args = sys.argv[1:]
    check = "--check" in args
    args = [a for a in args if a != "--check"]
    if len(args) > 1:
        sys.exit("usage: release-notes.py [--check] [version]")
    version = args[0].removeprefix("v") if args else current()

    body = notes(version)
    if body is None:
        sys.exit(f"CHANGELOG.md has no `## {version}` section: add one with the notes for {version}.")
    if not body:
        sys.exit(f"CHANGELOG.md has no notes under `## {version}`: add what changed in {version}.")
    if check:
        print(f"CHANGELOG.md has notes for {version}.")
    else:
        print(body)


if __name__ == "__main__":
    main()
