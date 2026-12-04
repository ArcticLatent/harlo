#!/usr/bin/env python3
"""Writes the website's theme builder data: site/builder-themes.js.

It holds every bundled theme (crates/harlo-core/themes/native/*.json, comments
dropped) and the keys of a theme's `colors` with whether a complete theme
must give each, read from crates/harlo-core/src/theme/semantic.rs, so the
builder offers what Harlo reads. Run it after a bundled theme or a key
changes; harlo-core's tests fail while the file is out of date.

    tools/site-themes.py          # write it
    tools/site-themes.py --check  # say whether it is current
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
THEMES = ROOT / "crates/harlo-core/themes/native"
SEMANTIC = ROOT / "crates/harlo-core/src/theme/semantic.rs"
OUT = ROOT / "site/builder-themes.js"


def strip_jsonc(text: str) -> str:
    """`text` without // and /* */ comments or trailing commas, strings kept."""
    out, i, n = [], 0, len(text)
    while i < n:
        c = text[i]
        if c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append(text[i : j + 1])
            i = j + 1
        elif text.startswith("//", i):
            i = text.find("\n", i)
            i = n if i < 0 else i
        elif text.startswith("/*", i):
            i = text.find("*/", i) + 2
        else:
            out.append(c)
            i += 1
    return re.sub(r",(\s*[}\]])", r"\1", "".join(out))


def keys() -> list[list]:
    """The keys of `colors`, in Harlo's order, each with whether it's required
    and the names of the colours it sets (site/theme-harlo.js reads them)."""
    source = SEMANTIC.read_text()
    constants = dict(re.findall(r'const ([A-Z_]+): &str = "([a-z-]+)";', source))
    block = source[source.index("const KEYS: &[Key] = &[") :]
    block = block[: block.index("\n];")]
    found = re.findall(r'\(\s*"([a-z.]+)",\s*&\[([^\]]*)\],\s*(true|false),?\s*\)', block)
    token = lambda t: t.strip('"') if t.startswith('"') else constants[t]
    return [
        [name, required == "true", [token(t.strip()) for t in tokens.split(",") if t.strip()]]
        for name, tokens, required in found
    ]


def build() -> str:
    themes = []
    for path in sorted(THEMES.glob("*.json")):
        theme = json.loads(strip_jsonc(path.read_text()))
        themes.append(theme)
    # Harlo's own first, then by name, as Settings lists them.
    themes.sort(key=lambda t: (not t["id"].startswith("harlo-"), t["name"].lower()))
    data = {"keys": keys(), "themes": themes}
    return (
        "// Written by tools/site-themes.py from Harlo's bundled themes; don't edit.\n"
        "window.HARLO_THEMES = "
        + json.dumps(data, ensure_ascii=False, separators=(",", ":"))
        + ";\n"
    )


def main() -> int:
    text = build()
    if "--check" in sys.argv[1:]:
        current = OUT.exists() and OUT.read_text() == text
        print("current" if current else f"{OUT.relative_to(ROOT)} is out of date")
        return 0 if current else 1
    OUT.write_text(text)
    print(f"wrote {OUT.relative_to(ROOT)} ({len(text) // 1024} KiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
