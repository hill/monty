# Guide

The documentation on the website. Every page describes a feature that works
today and shows it in code.

Two rules keep this directory honest.

1. Nothing here describes an unimplemented feature. The argument for a design
   lives in `docs/`, and a design for something unbuilt lives in
   `docs/proposals/`. Neither appears on the website.
2. Every program in these pages runs. `crates/monty-cli/tests/guide.rs` runs
   each `monty` block and compares what it prints with the `text` block under
   it. `MONTY_GUIDE=tables cargo test -p monty-cli --test guide` runs one page.
