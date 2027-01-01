import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test, { after } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { promisify } from "node:util";
import Realm from "realm";
import type { BeatmapSet } from "../scripts/client-model.ts";
import type {
  FixtureAsset,
  FixtureSong,
} from "../scripts/create-test-environment.ts";
import { hashedFilePath } from "../scripts/lazer-path.ts";

const environment = resolve("tests/environment");
const ffmpeg = process.env.FFMPEG_PATH || "ffmpeg";
const ffprobe = process.env.FFPROBE_PATH || "ffprobe";

after(() => Realm.shutdown());

async function output(command: string, args: string[]): Promise<Buffer> {
  const { stdout } = await promisify(execFile)(command, args, {
    encoding: "buffer",
  });
  return stdout;
}

async function probe(filename: string): Promise<{
  streams: { codec_name: string; width?: number; height?: number }[];
  format: { duration?: string; format_name: string };
}> {
  return JSON.parse(
    (
      await output(ffprobe, [
        "-v",
        "error",
        "-show_entries",
        "stream=codec_name,width,height:format=duration,format_name",
        "-of",
        "json",
        filename,
      ])
    ).toString(),
  );
}

test("generated Realm and hashed assets cover media containers without an osu! installation", async () => {
  const manifest = JSON.parse(
    await readFile(resolve(environment, "manifest.json"), "utf8"),
  ) as { songs: FixtureSong[] };
  assert.deepEqual(
    manifest.songs.map((song) => song.audio.filename.split(".").at(-1)),
    ["mp3", "ogg", "wav", "mp3"],
  );
  assert.deepEqual(
    manifest.songs.flatMap((song) =>
      song.video ? [song.video.filename.split(".").at(-1)] : [],
    ),
    ["mp4", "avi", "flv"],
  );
  assert.equal(new Set(manifest.songs.map((song) => song.color)).size, 4);

  const realm = new Realm({
    path: join(environment, "client.realm"),
    readOnly: true,
  });
  try {
    const sets = [...realm.objects<BeatmapSet>("BeatmapSet")];
    assert.equal(sets.length, manifest.songs.length);
    const backgroundColors = new Set<string>();
    const videoColors = new Set<string>();
    const loaded = new Map(
      sets.map((set) => [set.Beatmaps[0].Metadata?.Title, set]),
    );
    for (const expected of manifest.songs) {
      const set = loaded.get(expected.title);
      assert.ok(set, `Missing ${expected.title}`);
      assert.equal(set.Beatmaps[0].Length, 10000);
      const assets = [
        expected.audio,
        expected.background,
        expected.video,
        expected.storyboard,
        ...(expected.sprites ?? []),
        ...expected.maps.flatMap((map) => [map.file, map.background]),
      ].filter((asset): asset is FixtureAsset => asset !== undefined);
      assert.deepEqual(
        new Map(set.Files.map((file) => [file.Filename, file.File?.Hash])),
        new Map(assets.map((asset) => [asset.filename, asset.hash])),
      );

      for (const asset of assets) {
        const bytes = await readFile(hashedFilePath(environment, asset.hash));
        assert.equal(
          createHash("sha256").update(bytes).digest("hex"),
          asset.hash,
        );
      }

      const audioPath = hashedFilePath(environment, expected.audio.hash);
      const audio = await probe(audioPath);
      const audioExtension = expected.audio.filename.split(".").at(-1);
      assert.equal(
        audio.streams[0].codec_name,
        { mp3: "mp3", ogg: "vorbis", wav: "pcm_s16le" }[audioExtension!],
      );
      assert.ok(Math.abs(Number(audio.format.duration) - 10) < 0.1);
      const samples = await output(ffmpeg, [
        "-v",
        "error",
        "-i",
        audioPath,
        "-t",
        "0.1",
        "-ac",
        "1",
        "-ar",
        "8000",
        "-f",
        "s16le",
        "pipe:1",
      ]);
      assert.ok(
        samples.some((sample) => sample !== 0),
        `${expected.title} is silent`,
      );

      if (expected.background) {
        const backgroundPath = hashedFilePath(
          environment,
          expected.background.hash,
        );
        const image = await probe(backgroundPath);
        assert.equal(image.streams[0].width, 640);
        assert.equal(image.streams[0].height, 360);
        const pixels = await output(ffmpeg, [
          "-v",
          "error",
          "-i",
          backgroundPath,
          "-frames:v",
          "1",
          "-f",
          "rawvideo",
          "-pix_fmt",
          "rgb24",
          "pipe:1",
        ]);
        assert.equal(pixels.length, 640 * 360 * 3);
        const top = pixels.subarray(0, 3).toString("hex");
        const bottom = pixels
          .subarray(359 * 640 * 3, 359 * 640 * 3 + 3)
          .toString("hex");
        assert.notEqual(top, bottom, `${expected.title} background is flat`);
        backgroundColors.add(top);
      }
      if (expected.video) {
        const videoPath = hashedFilePath(environment, expected.video.hash);
        const video = await probe(videoPath);
        const videoExtension = expected.video.filename.split(".").at(-1);
        assert.match(video.format.format_name, new RegExp(videoExtension!));
        assert.equal(video.streams[0].codec_name, "h264");
        assert.equal(video.streams[0].width, 640);
        assert.equal(video.streams[0].height, 360);
        assert.ok(Math.abs(Number(video.format.duration) - 10) < 0.1);
        assert.ok((await stat(videoPath)).size < 100_000);
        const pixelAt = (time: string) =>
          output(ffmpeg, [
            "-v",
            "error",
            "-ss",
            time,
            "-i",
            videoPath,
            "-frames:v",
            "1",
            "-vf",
            "scale=1:1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
          ]);
        const first = await pixelAt("0");
        assert.notDeepEqual(first, await pixelAt("8"));
        videoColors.add(first.toString("hex"));
      }
    }
    assert.equal(backgroundColors.size, 3);
    assert.equal(videoColors.size, 3);
  } finally {
    realm.close();
  }
});

test(
  "a failed or interrupted rebuild keeps the old fixture and cleans up",
  { skip: process.platform === "win32" && "needs a shell script and signals" },
  async (t) => {
    const root = await mkdtemp(join(tmpdir(), "osu-rebuild-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const fixture = join(root, "tests", "environment");
    await mkdir(fixture, { recursive: true });
    await writeFile(join(fixture, "client.realm"), "previous");
    const encoder = join(root, "ffmpeg");
    const rebuild = async (script: string) => {
      await writeFile(encoder, `#!/bin/sh\n${script}\n`, { mode: 0o755 });
      // A separate process group receives signals the way a terminal sends them.
      return spawn(
        process.execPath,
        [resolve("scripts/create-test-environment.ts")],
        {
          cwd: root,
          detached: true,
          env: { ...process.env, FFMPEG_PATH: encoder },
          stdio: "ignore",
        },
      );
    };
    const assertUnchanged = async () => {
      assert.deepEqual(await readdir(join(root, "tests")), ["environment"]);
      assert.equal(
        await readFile(join(fixture, "client.realm"), "utf8"),
        "previous",
      );
    };

    const [failure] = await once(await rebuild("exit 1"), "exit");
    assert.equal(failure, 1);
    await assertUnchanged();

    const started = join(root, "started");
    const child = await rebuild(`touch "${started}"\nexec sleep 30`);
    const exit = once(child, "exit");
    for (let i = 0; i < 100 && !(await readdir(root)).includes("started"); i++)
      await sleep(50);
    process.kill(-child.pid!, "SIGINT");
    process.kill(-child.pid!, "SIGINT");
    assert.deepEqual(await exit, [130, null]);
    await assertUnchanged();
  },
);
