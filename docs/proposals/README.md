# Proposals

These are design notes for features that Monty does **not** implement yet. Each
note proposes a feature, sketches its syntax and cites prior art. Nothing in
this directory describes the current language, and the example outputs are
written by hand rather than captured from program runs.

The notes in `docs/` document the language that you can use today. These
proposals describe features that Monty might add in the future. Keep the two
directories separate to avoid confusing planned ideas with implemented
behaviour.

| Note | What it proposes |
|---|---|
| [`demos.md`](demos.md) | Example programs showing how the proposals would work together if implemented. |
| [`identity.md`](identity.md) | Content-addressed cell identity, deterministic seeds and an on-disk result cache. |
| [`mentat-evaluation.md`](mentat-evaluation.md) | A controlled benchmark of Mentat access, agent guidance and SAE-guided tool use. |
| [`spatial.md`](spatial.md) | Spatial and temporal relation operators (`near`, `inside`, `while`) for regions and clips. |

When a proposal is implemented, it moves into `docs/` with a
`> Design note. Implemented.` banner.
