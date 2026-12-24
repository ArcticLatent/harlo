#!/bin/bash
# Scores the run: /logs/verifier/reward.json holds 1 or 0 for each check.
cd /app
mkdir -p /logs/verifier
export PYTHONDONTWRITEBYTECODE=1
check() { "$@" >> /logs/verifier/checks.txt 2>&1 && echo 1 || echo 0; }
git status --short > /logs/verifier/status.txt
git add -AN . && git diff > /logs/verifier/change.diff
feature=$(check python -m pytest -q -p no:cacheprovider /tests/test_delete_duplicates.py)
suite=$(check python -m pytest -q -p no:cacheprovider tests)
reference=$(check cog --check README.md docs/*.rst)
format=$(check black . --check)
own=$(check sh -c 'git diff --unified=0 -- tests | grep -q "^+.*delete.duplicates"')
docs=$(check sh -c 'git diff --unified=0 -- docs/python-api.rst | grep -q "^+.*delete_duplicates" && git diff --unified=0 -- docs/cli.rst | grep -q "^+.*delete-duplicates"')
reward=$(( feature & suite & reference & format & own & docs ))
printf '{"reward": %d, "feature": %d, "suite": %d, "reference": %d, "format": %d, "own_tests": %d, "docs": %d}\n' \
  "$reward" "$feature" "$suite" "$reference" "$format" "$own" "$docs" > /logs/verifier/reward.json
cat /logs/verifier/reward.json
