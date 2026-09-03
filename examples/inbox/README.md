# Photo inbox

Drop photos in a folder. They get moved into folders named for what is
in them.

```
just run examples/inbox/sort.mt
```

```
8 photos in the inbox

  photo_01.jpg  ->  document/  (0.289)
  photo_02.jpg  ->  unsorted/  (-0.133)
  photo_03.jpg  ->  portrait/  (0.531)
  ...

  3  document
  2  landscape
  1  portrait
  1  screenshot
  1  unsorted
```

`sort.mt` copies `photos/` into `/tmp/monty-inbox` and sorts that. The
fixtures stay where they are, so the demo runs more than once.

## Without a model

`MONTY_FAKE=1` stands a deterministic fake in for every model call, so
the program runs with nothing installed. The fake scores by hashing the
file, so it picks arbitrary labels. The fixtures carry the names
`photo_01` upwards to avoid promising otherwise.

Real labels need a real model.

```
uv sync --extra media
ollama serve
ollama pull qwen3-vl:4b
```

## Two ways to run it

`sweep` files what is there now and returns. That suits cron or a manual
tidy-up.

`follow` returns a `Stream[Filed]` over `watch`, so it files each photo
as it lands and never returns. `sort.mt` carries it commented out at the
foot.

## What it decides

**Which folder.** `~` scores the photo against every label, and the best
label wins. A similarity score means nothing on its own, so every label
gets a score before one of them wins.

**When to give up.** The winner also has to beat `FLOOR`. Below that the
photo goes to `unsorted/`, because a wrong folder is worse than no
folder. Nobody looks in a folder they did not expect.

**What to do about two photos called `IMG_0001.jpg`.** The second gets
`2-IMG_0001.jpg`. `sys.move` refuses an occupied destination rather than
overwriting, so a silent loss is not reachable from here.

Every move is written to `manifest.tsv` next to the sorted folders, so a
bad run can be undone by hand.

## Files

| file | holds |
| --- | --- |
| `triage.mt` | the library, and eight tests that need no model |
| `sort.mt` | the runnable demo |
| `photos/` | eight small fixtures |
