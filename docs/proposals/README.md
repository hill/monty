# Proposals

Design notes for things monty does **not** do yet. They argue for a feature,
sketch its syntax and name its prior art, but nothing here describes the
language as it stands. The outputs in them are written by hand, not captured
from a run.

The notes in `docs/` describe the language you can actually use today. These
describe one it might become. Keep the two apart. A proposal that drifts into
the documentation is how a language ends up promising things it cannot do.

| Note | What it proposes |
|---|---|
| [`demos.md`](demos.md) | Programs that would be possible if every proposal landed. |
| [`identity.md`](identity.md) | Content-addressed cell identity, a stable seed and a result cache. |
| [`mentat-evaluation.md`](mentat-evaluation.md) | A controlled study of Mentat access, agent skill and SAE-guided tool use. |
| [`spatial.md`](spatial.md) | Spatial and temporal relations — `near`, `inside`, `while` — over regions and clips. |

A proposal graduates by being implemented and moved back into `docs/` with a
`> Design note. Implemented.` line.
