FROM docker.io/library/python:3.13-bookworm
RUN apt-get update \
 && apt-get install -y --no-install-recommends ripgrep jq procps ca-certificates \
 && rm -rf /var/lib/apt/lists/*
# The demo project: sqlite-utils 4.4 (Apache-2.0), at the commit of its release.
RUN git init -q /app && cd /app \
 && git fetch -q --depth 1 https://github.com/simonw/sqlite-utils ede1f8ff4d8b0c3de3559bebe92ee57c2d2bc564 \
 && git checkout -q FETCH_HEAD && rm -rf .git
WORKDIR /app
RUN pip install -q --root-user-action=ignore -e . --group dev --group docs
RUN git init -q -b main . && git config --global user.name dev && git config --global user.email dev@example.invalid \
 && git add -A && git commit -qm "sqlite-utils 4.4"
