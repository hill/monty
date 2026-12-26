/** The `monty` binary, which answers for the language wherever the site
 *  speaks of it. */
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export const ROOT = fileURLToPath(new URL("../../..", import.meta.url));

export const BINARY = process.env.MONTY ?? join(ROOT, "target/release/monty");

export function monty(args, input = "") {
  if (!existsSync(BINARY)) throw new Error(`there is no ${BINARY}, so run just rust-build`);
  // Run from a folder of its own, because a folder of a package's name in the
  // repository would stand in for the package that ships.
  return execFileSync(BINARY, args, { cwd: tmpdir(), input, encoding: "utf8", maxBuffer: 1 << 26 });
}
