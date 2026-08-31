# Guide

The documentation on the website. Every page describes a feature that works
today and shows it in code.

Two rules keep this directory honest.

1. Nothing here describes an unimplemented feature. The argument for a design
   lives in `docs/`, and a design for something unbuilt lives in
   `docs/proposals/`. Neither appears on the website.
2. Every program in these pages runs. `tests/test_guide.py` extracts each
   `monty` block and checks it, so a page cannot drift from the language.
