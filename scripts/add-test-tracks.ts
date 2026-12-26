import { existsSync } from "node:fs";
import { copyFile, mkdir, realpath, rename, stat } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { parseArgs as parseFlags } from "node:util";
import Realm from "realm";
import { type BeatmapSet, createBeatmapSet } from "./client-model.ts";
import {
  defaultLazerInstallPath,
  hashedFilePath,
  isAssetHash,
  resolveLazerInstallPath,
} from "./lazer-path.ts";

type Options = {
  query?: string;
  limit?: number;
  onlineIds?: number[];
  hashes?: string[];
};

function matchesQuery(set: BeatmapSet, query: string): boolean {
  return set.Beatmaps.some((map) =>
    [
      map.Metadata?.Title,
      map.Metadata?.TitleUnicode,
      map.Metadata?.Artist,
      map.Metadata?.ArtistUnicode,
    ].some((value) => value?.toLocaleLowerCase().includes(query)),
  );
}

function matchesExactSelector(
  set: BeatmapSet,
  onlineIds: ReadonlySet<number>,
  hashes: ReadonlySet<string>,
): boolean {
  return (
    onlineIds.has(set.OnlineID) ||
    hashes.has(set.Hash?.toLowerCase() ?? "") ||
    set.Beatmaps.some(
      (map) =>
        onlineIds.has(map.OnlineID) ||
        [map.MD5Hash, map.OnlineMD5Hash, map.Hash].some((hash) =>
          hashes.has(hash?.toLowerCase() ?? ""),
        ),
    )
  );
}

export async function addTestTracks(
  requestedSource: string,
  requestedEnvironment = resolve("tests/environment"),
  options: Options = {},
): Promise<number> {
  if (
    options.limit !== undefined &&
    (!Number.isSafeInteger(options.limit) ||
      options.limit < 1 ||
      options.limit > 100)
  )
    throw new Error("--limit must be an integer from 1 to 100.");
  const onlineIds = new Set(options.onlineIds ?? []);
  const hashes = new Set(
    (options.hashes ?? []).map((hash) => hash.toLowerCase()),
  );
  const exactSelection = onlineIds.size > 0 || hashes.size > 0;
  const limit = options.limit ?? (exactSelection ? Infinity : 5);
  const sourcePath = await realpath(
    await resolveLazerInstallPath(resolve(requestedSource)),
  );
  const environmentPath = await realpath(requestedEnvironment);
  if (sourcePath === environmentPath)
    throw new Error("The installed directory cannot be the test environment.");
  await stat(join(sourcePath, "client.realm"));
  await stat(join(environmentPath, "client.realm"));

  // Neither side gets a schema. osu!lazer raises its schema version between
  // releases, and Realm rejects a schema that does not match the file.
  const source = new Realm({
    path: join(sourcePath, "client.realm"),
    readOnly: true,
    disableFormatUpgrade: true,
  });
  try {
    const target = new Realm({ path: join(environmentPath, "client.realm") });
    try {
      const query = options.query?.trim().toLocaleLowerCase();
      const selected: BeatmapSet[] = [];
      for (const set of source
        .objects<BeatmapSet>("BeatmapSet")
        .sorted("DateAdded", true)) {
        if (set.DeletePending || !set.Beatmaps.length) continue;
        if (target.objectForPrimaryKey("BeatmapSet", set.ID)) continue;
        if (exactSelection && !matchesExactSelector(set, onlineIds, hashes))
          continue;
        if (query && !matchesQuery(set, query)) continue;
        selected.push(set);
        if (selected.length === limit) break;
      }

      for (const { File } of selected.flatMap((set) => [...set.Files])) {
        if (!File?.Hash || !isAssetHash(File.Hash)) continue;
        const destination = hashedFilePath(environmentPath, File.Hash);
        if (existsSync(destination)) continue;
        await mkdir(dirname(destination), { recursive: true });
        // An interrupted copy must not leave a truncated file under the final
        // name, where the next import would take it for a finished one.
        const partial = `${destination}.partial`;
        await copyFile(hashedFilePath(sourcePath, File.Hash), partial);
        await rename(partial, destination);
      }

      // Realm copies the linked objects of another database, limited to the
      // columns that the environment has.
      target.write(() => {
        for (const set of selected)
          createBeatmapSet(target, {
            ...set,
            Beatmaps: set.Beatmaps.map((map) => ({
              ...map,
              BeatmapSet: undefined,
            })),
          });
      });
      return selected.length;
    } finally {
      target.close();
    }
  } finally {
    source.close();
  }
}

function parseList(value: string, flag: string): string[] {
  const input = value.trim();
  if (input.startsWith("[") !== input.endsWith("]"))
    throw new Error(`Invalid list for ${flag}.`);
  const contents = input.startsWith("[") ? input.slice(1, -1) : input;
  const items = contents
    .split(",")
    .map((item) => item.trim().replace(/^(["'])(.*)\1$/, "$2"));
  if (items.some((item) => !item)) throw new Error(`Invalid list for ${flag}.`);
  return items;
}

export function parseArgs(args: string[]): {
  source: string;
  options: Options;
} {
  const { values } = parseFlags({
    args,
    options: {
      source: { type: "string" },
      query: { type: "string" },
      limit: { type: "string" },
      ids: { type: "string", multiple: true },
      hashes: { type: "string", multiple: true },
    },
  });
  return {
    source: values.source ?? defaultLazerInstallPath(),
    options: {
      query: values.query,
      limit: values.limit === undefined ? undefined : Number(values.limit),
      onlineIds: values.ids
        ?.flatMap((value) => parseList(value, "--ids"))
        .map((id) => {
          if (!/^[1-9]\d*$/.test(id) || !Number.isSafeInteger(Number(id)))
            throw new Error(`Invalid online ID: ${id}`);
          return Number(id);
        }),
      hashes: values.hashes
        ?.flatMap((value) => parseList(value, "--hashes"))
        .map((hash) => {
          if (!/^(?:[a-f\d]{32}|[a-f\d]{64})$/i.test(hash))
            throw new Error(`Invalid beatmap hash: ${hash}`);
          return hash.toLowerCase();
        }),
    },
  };
}

if (import.meta.main) {
  try {
    const { source, options } = parseArgs(process.argv.slice(2));
    const count = await addTestTracks(source, undefined, options);
    console.log(`Added ${count} beatmap set(s) to tests/environment.`);
  } finally {
    Realm.shutdown();
  }
}
