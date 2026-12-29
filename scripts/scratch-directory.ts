import { mkdtempSync, rmSync } from "node:fs";

/** Create a directory that is removed when the script ends, including on failure or Ctrl-C. */
export function scratchDirectory(prefix: string): string {
  const directory = mkdtempSync(prefix);
  process.on("exit", () => rmSync(directory, { recursive: true, force: true }));
  // Ctrl-C skips exit listeners by default. Keep listening, because npm can
  // forward a second signal while the cleanup is still running.
  process.on("SIGINT", () => process.exit(130));
  return directory;
}
