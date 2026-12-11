"""Every bundled theme in the real window, to look at.

    python3 -I tools/verify/themes.py [label] [--only id,id] [--modes dark,light]
                                      [--glass] [--import FOLDER]
                                      [--pairs id=id,id=id] [--before DIR,DIR]

One Harlo per appearance, in its own sandbox (the scripted model, a scratch
HOME). It is given a conversation, a change and a terminal once; then each
theme of that appearance is chosen in Settings → Appearance, as a person
would, and the same views are photographed in it: the start screen, the
conversation, a menu, the Changes panel, the terminal, and two Settings
pages (controls, and the theme cards). `--glass` turns translucent menus
and dialogs on first.

The bundled themes are Harlo's own theme files. With `--import FOLDER` the themes of that folder's
files in another editor's format (`imported-<name>`) follow them, which the
window is given as imported themes. `--pairs` then puts two themes' pictures
of each view side by side, the first of each pair on the left, in `pairs/`.
`--before DIR,DIR` does the same for each theme and its pictures in the
first of those earlier folders of pictures that has it, the earlier ones on
the left, in `before/`.

The pictures go to .impeccable/critique/shots/<date>-<label>/<theme id>/
(local-only), and beside them one sheet per theme with all its views, to
compare themes at a glance. Nothing is sent anywhere.
"""

import datetime
import json
import os
import re
import sys
import time
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path[:0] = [HERE, os.path.join(HERE, "scenarios")]

from driver import Failed, Harlo  # noqa: E402
from _common import close_sheet, composer, open_project_session, settings  # noqa: E402
from gallery import MARKDOWN, ask  # noqa: E402

SIZE = (1588, 947)
# The views photographed in each theme, in the order of its sheet.
VIEWS = ("home", "conversation", "menu", "changes", "terminal", "settings-general",
         "settings-appearance")
THEMES = os.path.join(ROOT, "crates", "harlo-core", "themes")

# Named and bright colours, one of the 256 and one given as red, green and blue.
COLOURS = ('for i in 1 2 3 4 5 6 7; do printf "\\033[3${i}m normal-$i \\033[9${i}m bright-$i \\033[0m"; '
           'done; printf "\\n\\033[90m grey \\033[97m white \\033[38;5;208m cube-208 '
           '\\033[38;2;255;0;128m true \\033[7m reversed \\033[0m\\n"\n')


def slug(name):
    """A theme's name as its id: lower case, anything but letters and
    digits as one hyphen."""
    return re.sub(r"[\W_]+", "-", name.lower()).strip("-")


def relaxed(text):
    """JSON with `//` comments and trailing commas, as plain JSON."""
    out, quoted, index = [], False, 0
    while index < len(text):
        c = text[index]
        if quoted:
            out.append(c)
            if c == "\\":
                index += 1
                out.append(text[index])
            elif c == '"':
                quoted = False
        elif c == '"':
            quoted = True
            out.append(c)
        elif text.startswith("//", index):
            index = text.find("\n", index)
            if index < 0:
                break
            continue
        else:
            out.append(c)
        index += 1
    return json.loads(re.sub(r",(\s*[}\]])", r"\1", "".join(out)))


def native(folder):
    """Harlo's own theme files in `folder`: id, name and mode of each."""
    found = []
    for name in sorted(os.listdir(folder)):
        if name.endswith(".json"):
            with open(os.path.join(folder, name), encoding="utf-8") as f:
                theme = relaxed(f.read())
            found.append((theme["id"], theme["name"], theme["appearance"]))
    return found


def families(folder):
    """The themes of the role-based theme files in `folder`: name and mode."""
    found = []
    for name in sorted(os.listdir(folder)):
        if not name.endswith(".json"):
            continue
        with open(os.path.join(folder, name), encoding="utf-8") as f:
            found += [(t["name"], t["appearance"]) for t in json.load(f)["themes"]]
    return found


def schemes(imported=None):
    """Every theme: its id, the name Settings shows, and its mode. Harlo's
    own theme files, then the themes of the `imported` folder."""
    found = native(os.path.join(THEMES, "native"))
    for name, mode in families(imported) if imported else []:
        # One named like a theme already there says it was imported.
        shown = f"{name} (imported)" if any(name == other for _, other, _ in found) else name
        found.append((f"imported-{slug(name)}", shown, mode))
    return found


def rail(e):
    # The row of panel tabs over the chat, or the bar along the bottom.
    return (40 < e.y < 85 and e.x > 60) or e.y > SIZE[1] - 45


def prepare(h):
    """A conversation with an answer, tool calls and an edit, and a terminal
    that has printed its colours."""
    open_project_session(h, title="Release notes")
    ask(h, "Write the release notes for 0.4, with the steps and where the build is.",
        [[("think", "Looking at what the release needs: the changelog, the version and a tag."),
          ("say", MARKDOWN)]])
    h.wait_says("everything for this release", timeout=40)
    todos = {"todos": [{"content": "Bump the version", "status": "completed", "priority": "high"},
                       {"content": "Tag the release", "status": "in_progress", "priority": "high"},
                       {"content": "Post the notes", "status": "pending", "priority": "medium"}]}
    ask(h, "Look at the text files, mark the first one edited, and plan the rest of the release.",
        [[("tool", 'glob {"pattern":"*.txt"}')], [("tool", 'read {"path":"a.txt"}')],
         [("tool", 'edit {"path":"a.txt","oldString":"alpha","newString":"alpha, edited"}')],
         [("tool", "todowrite " + json.dumps(todos))],
         [("say", "Edited a.txt and planned the rest.")]])
    h.wait_says("planned the rest", timeout=40)
    h.settle(1)
    h.click("Terminal", where=rail)
    h.settle(1.5)
    h.type(COLOURS)
    h.settle(1.0)
    h.click("Hide terminals")
    h.settle(0.5)


def choose(h, name):
    """Chooses the theme called `name` in Settings → Appearance."""
    settings(h, "Appearance")
    h.click(name)
    h.settle(0.6)


def views(h, folder):
    """Photographs each view in the theme now chosen; Settings is open."""
    def cap(name):
        h.shots_dir = folder
        h.shots = []
        path = h.shot(name)
        tidy = os.path.join(folder, f"{name}.png")
        os.replace(path, tidy)
        return tidy

    taken = [cap("settings-appearance")]
    h.click("General", where=lambda e: 60 < e.x < 560 and e.w > 100)
    h.settle(0.6)
    taken.append(cap("settings-general"))
    # Escape closes Settings from its search field.
    h.fill("Search settings", "")
    close_sheet(h)
    h.click("New session", role="Button", where=lambda e: e.x < 340)
    h.settle(0.8)
    taken.insert(0, cap("home"))
    h.click("Release notes", role=None, where=lambda e: e.y < 34)
    h.settle(1.0)
    taken.insert(1, cap("conversation"))
    foot = lambda e: e.y > SIZE[1] - 120
    h.click("Fake Coder", where=foot)
    h.settle(0.8)
    taken.insert(2, cap("menu"))
    h.key("Escape")
    h.settle(0.4)
    h.click("Changes", where=rail)
    h.settle(1.0)
    right = lambda e: e.x > SIZE[0] / 2 and e.role != "Tab"
    if h.find("a.txt", where=right):
        h.click("a.txt", role=None, where=right)
        h.settle(0.8)
    taken.insert(3, cap("changes"))
    if h.find("a.txt", where=right):
        h.click("a.txt", role=None, where=right)
    h.click("Changes", where=rail)
    h.settle(0.5)
    h.click("Terminal", where=rail)
    h.settle(1.0)
    taken.insert(4, cap("terminal"))
    h.click("Hide terminals")
    h.settle(0.4)
    return taken


def sheet(paths, out, title):
    """All of a theme's views on one picture."""
    from PIL import Image, ImageDraw

    scale = 0.5
    width, height = int(SIZE[0] * scale), int(SIZE[1] * scale)
    columns, gap, head = 4, 6, 22
    rows = -(-len(paths) // columns)
    board = Image.new("RGB", (columns * width + (columns + 1) * gap,
                              head + rows * height + (rows + 1) * gap), "#808080")
    ImageDraw.Draw(board).text((gap, 5), title, fill="#ffffff")
    for index, path in enumerate(paths):
        with Image.open(path) as picture:
            small = picture.convert("RGB").resize((width, height), Image.LANCZOS)
        board.paste(small, (gap + (index % columns) * (width + gap),
                            head + gap + (index // columns) * (height + gap)))
    board.save(out)


def beside(left, right, out):
    """Each view of two folders of pictures side by side, and all the views
    on one sheet at `out`.png. `left` and `right` are a folder and what to
    call it."""
    from PIL import Image, ImageDraw

    gap, head = 8, 24
    made = []
    for view in VIEWS:
        sides = [os.path.join(folder, f"{view}.png") for folder, _ in (left, right)]
        if not all(os.path.exists(path) for path in sides):
            continue
        board = Image.new("RGB", (2 * SIZE[0] + 3 * gap, head + SIZE[1] + 2 * gap), "#808080")
        draw = ImageDraw.Draw(board)
        for index, ((_, title), path) in enumerate(zip((left, right), sides)):
            x = gap + index * (SIZE[0] + gap)
            draw.text((x, 6), f"{title}: {view}", fill="#ffffff")
            with Image.open(path) as picture:
                board.paste(picture.convert("RGB"), (x, head + gap))
        path = f"{out}--{view}.png"
        board.save(path)
        made.append(path)
    if made:
        tall(made, f"{out}.png")


def pairs(root, wanted, names):
    """Each view of two themes side by side, the first on the left, and
    all of a pair's views on one sheet."""
    out = os.path.join(root, "pairs")
    for left, right in wanted:
        os.makedirs(out, exist_ok=True)
        sides = [(os.path.join(root, theme), f"{names.get(theme, theme)} ({theme})")
                 for theme in (left, right)]
        beside(sides[0], sides[1], os.path.join(out, f"{left}--{right}"))


def before(root, earlier, names):
    """Each theme photographed now beside its pictures in the first of the
    `earlier` folders that has it, those on the left."""
    out = os.path.join(root, "before")
    for theme, name in names.items():
        now = os.path.join(root, theme)
        was = next((os.path.join(folder, theme) for folder in earlier
                    if os.path.isdir(os.path.join(folder, theme))), None)
        if was and os.path.isdir(now):
            os.makedirs(out, exist_ok=True)
            beside((was, f"{name}, before"), (now, f"{name}, now"), os.path.join(out, theme))


def tall(paths, out):
    """Pictures of the same size under each other, at half size."""
    from PIL import Image

    with Image.open(paths[0]) as first:
        width, height = first.width // 2, first.height // 2
    board = Image.new("RGB", (width, height * len(paths)), "#808080")
    for index, path in enumerate(paths):
        with Image.open(path) as picture:
            board.paste(picture.convert("RGB").resize((width, height), Image.LANCZOS),
                        (0, index * height))
    board.save(out)


def sitting(root, mode, chosen, glass, imported=None):
    failed = []
    preferences = {"appearance": mode}
    if glass:
        preferences["glass"] = True
    env = {"HARLO_GUI_THEMES": imported} if imported else None
    with Harlo(f"themes-{mode}", os.path.join(root, "work"), size=SIZE, shared=True,
               preferences=preferences, env=env) as h:
        prepare(h)
        for theme, name, _ in chosen:
            started = time.time()
            folder = os.path.join(root, theme)
            os.makedirs(folder, exist_ok=True)
            try:
                choose(h, name)
                taken = views(h, folder)
                sheet(taken, os.path.join(root, f"{theme}.png"), f"{name} ({theme})")
                print(f"    {theme} ({time.time() - started:.0f} s)", flush=True)
            except Exception as e:  # one theme's failure leaves the rest to run
                failed.append((theme, str(e)))
                print(f"    {theme} failed: {e}", flush=True)
                traceback.print_exc(limit=2)
                for _ in range(3):
                    h.key("Escape")
                h.settle(0.5)
    return failed


def main():
    args = sys.argv[1:]
    option = lambda name: args[args.index(name) + 1].split(",") if name in args else None
    only, modes = option("--only"), option("--modes") or ["dark", "light"]
    imported = os.path.abspath(option("--import")[0]) if "--import" in args else None
    wanted = [tuple(pair.split("=")) for pair in option("--pairs") or []]
    earlier = [os.path.abspath(folder) for folder in option("--before") or []]
    skip = {value for name in ("--only", "--modes", "--import", "--pairs", "--before")
            if name in args
            for value in (name, args[args.index(name) + 1])} | {"--glass"}
    label = next((a for a in args if a not in skip), "themes")
    root = os.path.join(ROOT, ".impeccable", "critique", "shots",
                        f"{datetime.date.today().isoformat()}-{label}")
    os.makedirs(root, exist_ok=True)
    failed = []
    for mode in modes:
        chosen = [s for s in schemes(imported) if s[2] == mode and (not only or s[0] in only)]
        if not chosen:
            continue
        print(f"  {mode}: {len(chosen)} themes", flush=True)
        try:
            failed += sitting(root, mode, chosen, "--glass" in args, imported)
        except (Failed, OSError) as e:
            failed.append((mode, str(e)))
            traceback.print_exc(limit=3)
    names = {theme: name for theme, name, _ in schemes(imported)}
    pairs(root, wanted, names)
    before(root, earlier, {theme: name for theme, name in names.items()
                           if not only or theme in only})
    print(f"pictures in {os.path.relpath(root, ROOT)}")
    for theme, why in failed:
        print(f"FAILED {theme}: {why}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
