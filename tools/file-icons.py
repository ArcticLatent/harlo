#!/usr/bin/env python3
"""Brings in Harlo's file-type icons and writes the table that names them.

The icons are the SVGs of Catppuccin's icon theme for VS Code
(https://github.com/catppuccin/vscode-icons, MIT), in its Latte flavour for
light themes and its Mocha flavour for dark ones. Which file or folder gets
which icon is read from the theme's own tables (src/defaults/fileIcons.ts and
folderIcons.ts), so nothing is mapped by hand here.

    git clone --depth 1 --branch v1.26.0 https://github.com/catppuccin/vscode-icons
    python3 -I tools/file-icons.py vscode-icons

(from the repository root; needs nothing beyond Python). Writes

- crates/harlo/ui/file-icons/latte/*.svg and mocha/*.svg, the icons the
  tables name and the plain file and folder, unchanged;
- crates/harlo/ui/file-icons/LICENSE, the theme's licence;
- crates/harlo/src/file_icons/table.rs, the icons and what each is for.

Two things the tables say are read for Harlo, which knows a file by its name
and not by an editor's language:

- A language the theme names an icon for stands for the extension of the same
  name, where the theme names no icon for that extension itself (`diff`,
  `ini`, `sql`).
- An extension written as `folder/extension` (`workflows/yml`) is for files
  with that extension directly inside a folder of that name.

Names are compared in lower case, as the editor compares them.
"""

import json
import os
import re
import shutil
import sys

# The release the icons and tables are taken from.
UPSTREAM = "1.26.0"
FLAVOURS = ("latte", "mocha")

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "harlo")
ICONS = os.path.join(ROOT, "ui", "file-icons")
TABLE = os.path.join(ROOT, "src", "file_icons", "table.rs")

# The icons for a file and a folder the tables don't name.
FILE, FOLDER, FOLDER_OPEN = "_file", "_folder", "_folder_open"


def table(path, const):
    """An object literal of the theme's TypeScript, as Python data."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    start = text.index("= {", text.index(f"const {const}")) + 2
    body = text[start:text.index("\n}\n", start) + 2]
    body = re.sub(r"//[^\n]*", "", body)
    body = re.sub(r"'((?:[^'\\]|\\.)*)'", lambda m: json.dumps(m.group(1)), body)
    body = re.sub(r"\b(languageIds|fileExtensions|fileNames|folderNames)\s*:", r'"\1":', body)
    body = re.sub(r",(\s*[}\]])", r"\1", body)
    return json.loads(body)


def rust(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def pairs(name, doc, entries, index):
    lines = [f"/// {doc}", f"pub(super) static {name}: &[(&str, u16)] = &["]
    lines += [f"    ({rust(key)}, {index[icon]})," for key, icon in sorted(entries.items())]
    return lines + ["];", ""]


def main(source):
    with open(os.path.join(source, "package.json"), encoding="utf-8") as f:
        version = json.load(f)["version"]
    if version != UPSTREAM:
        sys.exit(f"{source} is release {version}; this script is written for {UPSTREAM}. "
                 "Read the release's tables, then change UPSTREAM.")
    files = table(os.path.join(source, "src", "defaults", "fileIcons.ts"), "fileIcons")
    folders = table(os.path.join(source, "src", "defaults", "folderIcons.ts"), "folderIcons")

    # A later icon takes a name an earlier one also claims, as the theme's own merge does.
    names, extensions, inside, languages = {}, {}, {}, {}
    for icon, entry in files.items():
        for name in entry.get("fileNames", []):
            names[name.lower()] = icon
        for extension in entry.get("fileExtensions", []):
            if "/" in extension:
                folder, _, extension = extension.rpartition("/")
                inside[f"{folder.lower()}/{extension.lower()}"] = icon
            else:
                extensions[extension.lower()] = icon
        for language in entry.get("languageIds", []):
            languages[language.lower()] = icon
    for language, icon in languages.items():
        extensions.setdefault(language, icon)
    folder_names = {}
    for icon, entry in folders.items():
        for name in entry.get("folderNames", []):
            folder_names[name.lower()] = f"folder_{icon}"

    # The plain ones first, then files' icons, then folders' as closed and open pairs.
    order = [FILE, FOLDER, FOLDER_OPEN] + sorted(files)
    for icon in sorted(folders):
        order += [f"folder_{icon}", f"folder_{icon}_open"]
    index = {icon: at for at, icon in enumerate(order)}

    for flavour in FLAVOURS:
        target = os.path.join(ICONS, flavour)
        shutil.rmtree(target, ignore_errors=True)
        os.makedirs(target)
        for icon in order:
            shutil.copyfile(os.path.join(source, "icons", flavour, icon + ".svg"),
                            os.path.join(target, icon + ".svg"))
    shutil.copyfile(os.path.join(source, "LICENSE"), os.path.join(ICONS, "LICENSE"))

    out = [
        "//! The file-type icons and what each is for.",
        "//!",
        f"//! Written by `tools/file-icons.py` from Catppuccin's icon theme for VS Code, release {UPSTREAM}",
        "//! (<https://github.com/catppuccin/vscode-icons>, MIT). Don't edit it by hand.",
        "",
        "use super::Art;",
        "",
        "/// The icon for a file no name or extension tells.",
        f"pub(super) const FILE: u16 = {index[FILE]};",
        "",
        "/// The icon for a folder no name tells, closed. An open folder's icon follows its closed one.",
        f"pub(super) const FOLDER: u16 = {index[FOLDER]};",
        "",
        "/// Every icon: its name, and its drawing for light and for dark themes.",
        "pub(super) static ICONS: &[Art] = &[",
    ]
    for icon in order:
        out += [
            "    Art {",
            f"        name: {rust(icon)},",
            f'        latte: include_bytes!("../../ui/file-icons/latte/{icon}.svg"),',
            f'        mocha: include_bytes!("../../ui/file-icons/mocha/{icon}.svg"),',
            "    },",
        ]
    out += ["];", ""]
    out += pairs("FILE_NAMES", "Whole file names, in lower case and in order.", names, index)
    out += pairs("EXTENSIONS", "What follows a dot in a file's name, in lower case and in order.", extensions, index)
    out += pairs("INSIDE", "An extension in a folder, as `folder/extension`, in lower case and in order.",
                 inside, index)
    out += pairs("FOLDER_NAMES", "Folder names, in lower case and in order, with their closed icons.",
                 folder_names, index)
    with open(TABLE, "w", encoding="utf-8") as f:
        f.write("\n".join(out))
    print(f"{len(order)} icons in each of {len(FLAVOURS)} flavours; {len(names)} names, "
          f"{len(extensions)} extensions, {len(inside)} in a folder, {len(folder_names)} folder names")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
