/** The commit the site was built from, read at build time.
 *
 *  This is deliberately not in the generated JSON. Recording it there makes
 *  the file dirty the instant you commit, so it would never be in step with
 *  the tree it describes. */
import { execSync } from "node:child_process";

export const COMMIT = (() => {
  try {
    return execSync("git rev-parse --short HEAD").toString().trim();
  } catch {
    return "main";
  }
})();
