import { execFileSync } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import Realm from "realm";
import { writeBeatmapSets } from "./client-model.ts";
import { scratchDirectory } from "./scratch-directory.ts";

const sizes = process.argv.slice(2).map(Number);
if (!sizes.length) sizes.push(3000, 25000);
if (
  !sizes.every((size) => Number.isSafeInteger(size) && size > 0 && size <= 1e6)
)
  throw new Error("Expected song counts between 1 and 1000000.");

const binary = resolve(
  process.env.CARGO_TARGET_DIR || "target",
  "release",
  process.platform === "win32" ? "osu-media-player.exe" : "osu-media-player",
);
const rounds = 9;

function* syntheticSets(count: number) {
  const added = new Date("2025-01-01T00:00:00Z");
  for (let i = 0; i < count; i++)
    yield {
      ID: new Realm.BSON.UUID(),
      OnlineID: i + 1,
      DateAdded: added,
      DeletePending: false,
      Files: [
        {
          Filename: "song.mp3",
          File: { Hash: (i + 1).toString(16).padStart(64, "0") },
        },
      ],
      Beatmaps: [
        {
          ID: new Realm.BSON.UUID(),
          MD5Hash: i.toString(16).padStart(32, "0"),
          Status: 0,
          OnlineID: i + 1,
          Length: 60000,
          BPM: i % 200,
          StarRating: i % 10,
          LastLocalUpdate: added,
          Metadata: {
            Title: `Song ${String(i).padStart(5, "0")}`,
            Artist: "Artist",
            AudioFile: "song.mp3",
          },
        },
      ],
    };
}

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

console.log(
  "End-to-end indexing process times including title ordering and facets. The operating system file cache stays warm. No GPU or playback.",
);
const scratch = scratchDirectory(join(tmpdir(), "omp-benchmark-"));
for (const count of sizes) {
  const library = join(scratch, String(count));
  const cache = join(library, "cache");
  mkdirSync(library, { recursive: true });
  writeBeatmapSets(library, syntheticSets(count));
  const cold: number[] = [];
  const warm: number[] = [];
  for (let round = 0; round < rounds; round++) {
    for (const results of [cold, warm]) {
      const start = performance.now();
      const summary = execFileSync(
        binary,
        ["--headless", "--mute", "--library", library, "--cache-dir", cache],
        { encoding: "utf8", windowsHide: true },
      );
      results.push(performance.now() - start);
      if (!summary.startsWith(`${count} songs,`)) throw new Error(summary);
    }
    rmSync(cache, { recursive: true });
  }
  rmSync(library, { recursive: true });
  summarize(`${count} songs with an empty index`, cold);
  summarize(`${count} songs with a saved index`, warm);
}
Realm.shutdown();
