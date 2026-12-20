import { execFileSync } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import Realm from "realm";
import { writeStreamingFixture } from "../tests/streaming-fixture";

const sizes = process.argv.slice(2).map(Number);
if (!sizes.length) sizes.push(3000, 25000);
const binary = resolve(
  process.env.CARGO_TARGET_DIR || "target",
  "release",
  process.platform === "win32" ? "osu-media-player.exe" : "osu-media-player",
);
const rounds = 9;
function summarize(label: string, values: number[]) {
  const times = values.sort((a, b) => a - b);
  console.log(
    label,
    "median",
    times[Math.floor(rounds / 2)].toFixed(1),
    "ms, range",
    times[0].toFixed(1),
    "to",
    times[rounds - 1].toFixed(1),
    "ms",
  );
}
try {
  console.log(
    "End-to-end indexing process times including title ordering and facets. The operating system file cache stays warm. No GPU or playback.",
  );
  for (const count of sizes) {
    if (!Number.isSafeInteger(count) || count < 1 || count > 1000000)
      throw new Error("Expected a song count between 1 and 1000000.");
    const library = await mkdtemp(join(tmpdir(), "omp-benchmark-"));
    try {
      writeStreamingFixture(library, count);
      const cold: number[] = [];
      const warm: number[] = [];
      for (let round = 0; round < rounds; round++) {
        const cache = join(library, "cache-" + round);
        for (const results of [cold, warm]) {
          const start = performance.now();
          const summary = execFileSync(
            binary,
            [
              "--headless",
              "--mute",
              "--library",
              library,
              "--cache-dir",
              cache,
            ],
            { encoding: "utf8", windowsHide: true },
          );
          results.push(performance.now() - start);
          if (!summary.startsWith(count + " songs,")) throw new Error(summary);
        }
        await rm(cache, { recursive: true });
      }
      summarize(count + " songs with an empty index", cold);
      summarize(count + " songs with a saved index", warm);
    } finally {
      await rm(library, { recursive: true, force: true });
    }
  }
} finally {
  Realm.shutdown();
}
