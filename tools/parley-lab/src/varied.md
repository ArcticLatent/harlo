## Check the project cache

Start small. Record one lookup before changing the cache.

A project can have a few short notes, hundreds of generated files, or both. A single **project-local index** keeps a lookup in one place. The source tree remains the authority: losing the index must never lose the project.

1. Pick a revision and record its identifier.
2. Check whether the index already has a complete entry.
3. On a miss, build the result in memory and publish it only after the revision is checked again.

```rust
let key = (project, revision);
if let Some(result) = index.get(&key) {
    return Ok(result.clone());
}
let result = build(project)?;
index.insert(key, result.clone());
```

## Try different inputs

Use a short label like **Café** alongside a longer name such as `project-with-a-very-long-unbroken-directory-name-for-checking-line-wrapping-in-a-narrow-window`. Keep the original spelling when copying the result.

| Input | First lookup | Next lookup |
| --- | --- | --- |
| Empty folder | Save an empty result | Read the result |
| One file | Read and index the file | Read the entry |
| Many files | Build the index once | Avoid a second full scan |
| Changed revision | Ignore the stale entry | Reuse the new result |

A missing file is different from an empty file. If the source disappears while the scan is running, leave the previous entry alone and report what changed. This matters most for a project that is being edited while a long scan is underway.

## Check the result

1. Open the project twice without editing anything.
2. Rename a file, then repeat the same lookup.
3. Clear the generated index and verify the project itself is unchanged.

```text
first run      miss  →  save entry
second run     hit   →  read entry
after rename   miss  →  refresh entry
```

| Check | Expected |
| --- | --- |
| Cold start | One scan |
| Warm start | No extra scan |
| Reset | Original files intact |

The final check is simple: **the original files stay untouched**. Only the index should change.
