// The changes of a release, written by hand in release/notes/<version>.md. They go above the
// download table of the draft release. Every release needs the file, except nightly builds, which
// are tagged automatically.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

import { channelOf } from "./config.mjs";
import { root } from "./version.mjs";

export function releaseChanges(version, directory = root) {
  const path = `release/notes/${version}.md`;
  const file = join(directory, path);
  const changes = existsSync(file) ? readFileSync(file, "utf8").trim() : "";
  if (!changes && channelOf(version) !== "nightly") {
    throw new Error(`${path} is missing or empty; describe the changes of ${version} there`);
  }
  return changes;
}
