#!/bin/bash
# The reference solution: shows that the checks can be met.
cd /app && git apply "$(dirname "$0")/change.patch" && cog -r README.md docs/*.rst > /dev/null && black -q .
