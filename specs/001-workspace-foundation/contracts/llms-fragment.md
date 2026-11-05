# Contract: llms.md fragment

Every publishable crate and every TS package ships `llms.md` next to its manifest:

```markdown
## Purpose
One paragraph. First sentence is the index one-liner.

## When not to use
Bullets.

## Features
- `postgres`: ...
(every cargo feature must be mentioned)

## Environment
| Variable | Default | Meaning |

## Wiring example
```rust
// minimal, compiles as a doctest in the crate's lib.rs as well
```

## Test adapter
`MemoryFoo` — what it fakes and how to construct it.
```

Generator errors (exit 1): missing file for a publishable member; missing/misordered heading; empty section; no code fence in Wiring example.
Generator warnings (stderr, exit 0): cargo feature not mentioned under Features.
