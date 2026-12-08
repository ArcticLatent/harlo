#!/usr/bin/env python3
"""Tidies what a run of the iPhone UI tests left, for tools/ios/ui-tests.sh.

    results.py <folder> <run> <device>   names each attachment in
                                         <folder>/raw as the test named it,
                                         writes failures.txt, says how the
                                         run went
    results.py --index <folder>          writes INDEX.md over every run
"""
import json
import os
import re
import sys


def read(path, otherwise):
    """The JSON in `path`, or `otherwise` when it isn't there or is broken."""
    try:
        with open(path) as file:
            return json.load(file)
    except (OSError, ValueError):
        return otherwise


def tidy(out, name, device):
    """Names the attachments, lists the failures, prints the outcome."""
    raw = os.path.join(out, "raw")
    # Each attachment by its name in the test: 01-dashboard.png,
    # audit-dashboard.txt.
    for test in read(os.path.join(raw, "manifest.json"), []):
        for attachment in test.get("attachments", []):
            human = attachment.get("suggestedHumanReadableName") or attachment["exportedFileName"]
            base, ext = os.path.splitext(human)
            base = re.sub(r"_\d+_[0-9A-Fa-f-]{36}$", "", base)
            # (An upload refuses " : < > | * ? \r \n in a name: a failed
            # query's debug description names its element in quotes.)
            base = re.sub(r'[":<>|*?\r\n]', "", base)
            os.replace(os.path.join(raw, attachment["exportedFileName"]), os.path.join(out, base + ext))
    summary = read(os.path.join(out, "summary.json"), {})
    failures = summary.get("testFailures", [])
    with open(os.path.join(out, "failures.txt"), "w") as file:
        for failure in failures:
            file.write(f"{failure.get('testName')}: {failure.get('failureText')}\n")
    passed, failed = summary.get("passedTests", "?"), summary.get("failedTests", "?")
    print(f"{name} on {device}: {passed} passed, {failed} failed")
    # (On GitHub each failure is an annotation on the run.)
    mark = "::error::" if os.environ.get("GITHUB_ACTIONS") else "  "
    for failure in failures[:30]:
        print(f"{mark}{name}: {failure.get('testName')}: {failure.get('failureText')}")


def index(root):
    """Lists every run's pictures, audits and failures in INDEX.md."""
    lines = ["# iPhone UI tests", ""]
    for run in sorted(os.listdir(root)):
        folder = os.path.join(root, run)
        if not os.path.isdir(folder):
            continue
        summary = read(os.path.join(folder, "summary.json"), {})
        lines += [
            f"## {run}",
            "",
            f"{summary.get('passedTests', '?')} passed, {summary.get('failedTests', '?')} failed",
            "",
        ]
        try:
            with open(os.path.join(folder, "failures.txt")) as file:
                lines += [f"- FAILED {line.strip()}" for line in file if line.strip()]
        except OSError:
            pass
        files = sorted(os.listdir(folder))
        lines += [f"- {run}/{name}" for name in files if name.endswith(".png")]
        audits = [name for name in files if name.startswith("audit-")]
        if audits:
            lines += ["", f"Accessibility audits: {', '.join(audits)}"]
        lines.append("")
    with open(os.path.join(root, "INDEX.md"), "w") as file:
        file.write("\n".join(lines))


def main():
    args = sys.argv[1:]
    if len(args) == 2 and args[0] == "--index":
        index(args[1])
    elif len(args) == 3:
        tidy(*args)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
