#!/usr/bin/env python3
"""Fails when the Android app's Kotlin holds a text for people.

Texts belong in Rust (crates/halo-ffi/src/words.rs, or the screen's data).
Allowed in Kotlin: technical names ("album:", "halo-start"), font files and the
icons' shapes. Usage: check-kotlin-texts.py [folder]
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
STRING = re.compile(r'"""(.*?)"""|"((?:\\.|\$\{[^}]*\}|[^"\\])*)"', re.S)
COMMENT = re.compile(r'/\*.*?\*/|(?<!:)//[^\n]*', re.S)
FILE = re.compile(r"[\w-]+\.\w{2,4}")


def for_people(text):
    text = re.sub(r"\$\{[^}]*\}|\$\w+", " ", text)
    if FILE.fullmatch(text.strip()):
        return False
    words = re.findall(r"[^\W\d_]{2,}", text)
    # A capital letter or more than one word: nobody names a thread like that.
    return any(w[0].isupper() for w in words) or (len(words) > 1 and " " in text.strip())


def main():
    folder = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "android/app/src/main"
    found = []
    for path in sorted(folder.rglob("*.kt")):
        # (The shapes are paths of letters and numbers.)
        if path.name == "Icons.kt":
            continue
        code = path.read_text(encoding="utf-8")
        code = COMMENT.sub(lambda m: "\n" * m[0].count("\n"), code)
        for m in STRING.finditer(code):
            text = m[1] if m[1] is not None else m[2]
            if for_people(text):
                found.append(f"{path}:{code.count(chr(10), 0, m.start()) + 1}: {text!r}")
    for path in sorted(folder.rglob("res/values*/*.xml")):
        for m in re.finditer(r"<string\b[^>]*>(.*?)</string>", path.read_text(encoding="utf-8"), re.S):
            found.append(f"{path}: {m[1]!r}")
    if found:
        print("Texts for people belong in Rust (crates/halo-ffi/src/words.rs):", *found, sep="\n  ")
        return 1
    print("No texts for people in Kotlin.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
