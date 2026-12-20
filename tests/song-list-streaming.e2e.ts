import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import { build } from "esbuild";
import Realm from "realm";
import { writeStreamingFixture } from "./streaming-fixture";
import type { loadSongListInWorker } from "../src/main/song-list/loader";

const directory = await mkdtemp(join(process.cwd(), ".streaming-test-"));
const songCount = 3000;
try {
  await build({
    entryPoints: [
      "src/main/song-list/worker.ts",
      "src/main/song-list/loader.ts",
    ],
    outdir: directory,
    entryNames: "song-list-[name]",
    outExtension: { ".js": ".cjs" },
    bundle: true,
    platform: "node",
    format: "cjs",
    external: ["realm"],
  });
  const loader = createRequire(import.meta.url)(
    join(directory, "song-list-loader.cjs"),
  ) as {
    loadSongListInWorker: typeof loadSongListInWorker;
    waitForSongListWorkers: () => Promise<void>;
  };
  writeStreamingFixture(directory, songCount);
  for (const stopAt of ["complete", "early", "reading", "indexing"] as const) {
    const controller = new AbortController();
    const counts: number[] = [];
    let stopped = false;
    const stop = () => {
      stopped = true;
      controller.abort(new Error(`Stopped during ${stopAt}`));
    };
    const load = loader.loadSongListInWorker(
      directory,
      (progress) => {
        if (stopAt === "reading" && progress.phase === "reading") stop();
        if (stopAt === "indexing" && progress.phase === "indexing") stop();
      },
      controller.signal,
      (index) => {
        counts.push(index.summary.songCount);
        if (stopAt === "early" && counts.length === 1) stop();
      },
    );
    if (stopAt === "complete") {
      const index = await load;
      assert.equal(index.summary.songCount, songCount);
      assert.equal(index.query().total, songCount);
      assert.equal(counts[0], 1);
      assert.equal(counts.at(-1), songCount);
    } else {
      await assert.rejects(load, new RegExp(`Stopped during ${stopAt}`));
      assert.equal(stopped, true);
    }
    await loader.waitForSongListWorkers();
    console.log(`Song list worker / ${stopAt}: passed`);
  }
} finally {
  Realm.shutdown();
  await rm(directory, { recursive: true, force: true });
}
