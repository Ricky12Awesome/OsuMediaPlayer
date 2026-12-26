import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test, { after, type TestContext } from "node:test";
import Realm from "realm";
import { addTestTracks, parseArgs } from "../scripts/add-test-tracks.ts";
import { type BeatmapSet, writeBeatmapSets } from "../scripts/client-model.ts";
import { hashedFilePath } from "../scripts/lazer-path.ts";

after(() => Realm.shutdown());

/** An empty osu! installation and a test environment with one song. */
async function libraries(t: TestContext) {
  const directory = await mkdtemp(join(tmpdir(), "osu-import-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const source = join(directory, "source");
  const target = join(directory, "target");
  await mkdir(source);
  await mkdir(target);
  await addSong(target, "Fixture Track", 900001);
  return { source, target };
}

/** Add a song whose audio asset is its title, and return the asset's hash. */
async function addSong(
  directory: string,
  title: string,
  onlineId: number,
  { set = {}, map = {} }: { set?: object; map?: object } = {},
): Promise<string> {
  const contents = `${title} audio`;
  const hash = createHash("sha256").update(contents).digest("hex");
  const path = hashedFilePath(directory, hash);
  await mkdir(dirname(path), { recursive: true });
  await writeFile(path, contents);
  writeBeatmapSets(directory, [
    {
      ID: new Realm.BSON.UUID(),
      OnlineID: onlineId,
      DateAdded: new Date("2025-01-01T00:00:00Z"),
      DeletePending: false,
      Files: [{ Filename: "audio.mp3", File: { Hash: hash } }],
      Beatmaps: [
        {
          ID: new Realm.BSON.UUID(),
          Status: 0,
          OnlineID: onlineId,
          Length: 1000,
          BPM: 120,
          StarRating: 2,
          Metadata: {
            Title: title,
            Artist: "Test Artist",
            AudioFile: "audio.mp3",
            UserTags: ["stream", "tech"],
          },
          ...map,
        },
      ],
      ...set,
    },
  ]);
  return hash;
}

/** Read each set as plain data, keyed by the title of its first beatmap. */
function songs(directory: string) {
  const realm = new Realm({
    path: join(directory, "client.realm"),
    readOnly: true,
  });
  try {
    return Object.fromEntries(
      [...realm.objects<BeatmapSet>("BeatmapSet")].map((set) => {
        const [map] = set.Beatmaps;
        assert.ok(map.BeatmapSet?.ID.equals(set.ID), "missing back link");
        return [
          map.Metadata?.Title,
          {
            metadata: JSON.parse(JSON.stringify(map.Metadata)),
            files: [...set.Files].map((file) => [
              file.Filename,
              file.File?.Hash,
            ]),
          },
        ];
      }),
    );
  } finally {
    realm.close();
  }
}

const titles = (directory: string) => Object.keys(songs(directory)).sort();

test("parses command-line lists, limits and sources", () => {
  const hash = "a".repeat(32);
  const { source, options } = parseArgs([
    ...["--source", "/osu", "--limit", "7"],
    ...["--ids", "[345678, 3456789]", "--ids", "234789"],
    ...["--hashes", `["${hash.toUpperCase()}"]`],
  ]);
  assert.equal(source, "/osu");
  assert.equal(options.limit, 7);
  assert.deepEqual(options.onlineIds, [345678, 3456789, 234789]);
  assert.deepEqual(options.hashes, [hash]);
  for (const [args, message] of [
    [["--ids", "[123, nope]"], /Invalid online ID/],
    [["--ids", "[123"], /Invalid list/],
    [["--hashes", "1234"], /Invalid beatmap hash/],
    [["--ids", "--limit"], /--ids/],
    [["--unknown"], /--unknown/],
  ] as const)
    assert.throws(() => parseArgs([...args]), message);
});

test("imports multiple sets selected by set and beatmap IDs or hashes", async (t) => {
  const { source, target } = await libraries(t);
  await addSong(source, "Set ID", 123, { map: { OnlineID: 1001 } });
  await addSong(source, "Map ID", 124, { map: { OnlineID: 1002 } });
  await addSong(source, "Map MD5", 125, { map: { MD5Hash: "a".repeat(32) } });
  await addSong(source, "Set Hash", 126, { set: { Hash: "b".repeat(64) } });
  await addSong(source, "Unselected", 127);

  const options = {
    onlineIds: [123, 1002],
    hashes: ["A".repeat(32), "b".repeat(64)],
  };
  assert.equal(await addTestTracks(source, target, options), 4);
  assert.deepEqual(titles(target), [
    "Fixture Track",
    "Map ID",
    "Map MD5",
    "Set Hash",
    "Set ID",
  ]);
});

test("adds selected installed sets without changing the source or adding duplicates", async (t) => {
  const { source, target } = await libraries(t);
  const hash = await addSong(source, "Alpha Track", 123);
  await addSong(source, "Beta Track", 124);
  const database = await readFile(join(source, "client.realm"));

  await assert.rejects(
    addTestTracks(source, source),
    /cannot be the test environment/,
  );
  assert.equal(await addTestTracks(source, target, { query: "alpha" }), 1);
  assert.equal(
    await readFile(hashedFilePath(target, hash), "utf8"),
    "Alpha Track audio",
  );
  assert.equal(await addTestTracks(source, target, { query: "alpha" }), 0);
  assert.deepEqual(titles(target), ["Alpha Track", "Fixture Track"]);
  assert.deepEqual(songs(target)["Alpha Track"], songs(source)["Alpha Track"]);
  assert.deepEqual(await readFile(join(source, "client.realm")), database);
});

test("shares repeated files and never follows a malformed hash", async (t) => {
  const { source, target } = await libraries(t);
  const hash = createHash("sha256").update("Shared File audio").digest("hex");
  const files = [
    { Filename: "audio.mp3", File: { Hash: hash } },
    { Filename: "copy.mp3", File: { Hash: hash } },
    { Filename: "escape.mp3", File: { Hash: "../../../escape" } },
    { Filename: "unlinked.mp3" },
  ];
  await addSong(source, "Shared File", 123, { set: { Files: files } });

  assert.equal(await addTestTracks(source, target), 1);
  assert.deepEqual(songs(target)["Shared File"].files.slice(0, 2), [
    ["audio.mp3", hash],
    ["copy.mp3", hash],
  ]);
  const assets = await readdir(join(target, "files"), {
    recursive: true,
    withFileTypes: true,
  });
  assert.equal(assets.filter((entry) => entry.isFile()).length, 2);
});

test("reads a source with a newer osu!lazer schema", async (t) => {
  const { source, target } = await libraries(t);
  await addSong(source, "Newer Schema", 123);
  const path = join(source, "client.realm");
  const current = new Realm({ path });
  const { schema, schemaVersion } = current;
  current.close();
  for (const type of schema)
    if (type.name === "BeatmapSet")
      Object.assign(type.properties, { OnlineOffset: "int" });
  new Realm({ path, schema, schemaVersion: schemaVersion + 1 }).close();

  assert.equal(await addTestTracks(source, target), 1);
  assert.deepEqual(titles(target), ["Fixture Track", "Newer Schema"]);
});

test("missing source assets leave the test Realm unchanged", async (t) => {
  const { source, target } = await libraries(t);
  const hash = await addSong(source, "Missing Audio", 125);
  await rm(hashedFilePath(source, hash));
  await assert.rejects(addTestTracks(source, target), /ENOENT/);
  assert.deepEqual(titles(target), ["Fixture Track"]);
});

test("finishes a copy that an earlier import left incomplete", async (t) => {
  const { source, target } = await libraries(t);
  const hash = await addSong(source, "Interrupted", 126);
  const asset = hashedFilePath(target, hash);
  await mkdir(dirname(asset), { recursive: true });
  await writeFile(`${asset}.partial`, "Inter");
  assert.equal(await addTestTracks(source, target), 1);
  assert.equal(await readFile(asset, "utf8"), "Interrupted audio");
  assert.deepEqual(await readdir(dirname(asset)), [hash]);
});
