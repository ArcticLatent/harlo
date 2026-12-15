## Keep the cache local

Use **one SQLite file per project**. That keeps lookups fast and makes it easy to clear one project without touching another.

1. Open the database when a session starts.
2. Read the last successful result before scheduling work.

```rust
let key = format!("{project}:{revision}");
let cached = cache.get(&key)?;
```

| Event | Action | Result |
| --- | --- | --- |
| Cache hit | Read the entry | No extra work |
| Cache miss | Rebuild once | Save the result |

The original files stay untouched. **Only the cache changes.**
