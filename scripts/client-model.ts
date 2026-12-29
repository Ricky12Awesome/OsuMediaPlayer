import { join } from "node:path";
import Realm from "realm";

// The fields the scripts read back. Realm checks the values they write.
type Beatmap = {
  OnlineID: number;
  Hash: string | null;
  MD5Hash: string | null;
  OnlineMD5Hash: string | null;
  Length: number;
  Metadata: {
    Title: string | null;
    TitleUnicode: string | null;
    Artist: string | null;
    ArtistUnicode: string | null;
  } | null;
  BeatmapSet: BeatmapSet | null;
};

export type BeatmapSet = {
  ID: Realm.BSON.UUID;
  OnlineID: number;
  Hash: string | null;
  DeletePending: boolean;
  Beatmaps: Beatmap[];
  Files: { Filename: string | null; File: { Hash: string | null } | null }[];
};

// The part of osu!lazer's client.realm that native/realm/reader.cpp and the
// track importer read. The reader takes a missing column as empty, so add a
// column here when it starts reading another one.
const schema: Realm.ObjectSchema[] = [
  {
    name: "Beatmap",
    primaryKey: "ID",
    properties: {
      ID: "uuid",
      DifficultyName: "string?",
      Metadata: "BeatmapMetadata",
      BeatmapSet: "BeatmapSet",
      Status: "int",
      OnlineID: "int",
      Length: "double",
      BPM: "double",
      Hash: "string?",
      StarRating: "double",
      MD5Hash: "string?",
      OnlineMD5Hash: "string?",
      LastLocalUpdate: "date?",
      LastOnlineUpdate: "date?",
      LastPlayed: "date?",
    },
  },
  {
    name: "BeatmapCollection",
    primaryKey: "ID",
    properties: {
      ID: "uuid",
      Name: "string?",
      BeatmapMD5Hashes: "string?[]",
    },
  },
  {
    name: "BeatmapMetadata",
    properties: {
      Title: "string?",
      TitleUnicode: "string?",
      Artist: "string?",
      ArtistUnicode: "string?",
      Source: "string?",
      Tags: "string?",
      AudioFile: "string?",
      BackgroundFile: "string?",
      UserTags: "string?[]",
    },
  },
  {
    name: "BeatmapSet",
    primaryKey: "ID",
    properties: {
      ID: "uuid",
      OnlineID: "int",
      DateAdded: "date",
      DateSubmitted: "date?",
      DateRanked: "date?",
      Beatmaps: "Beatmap[]",
      Files: "RealmNamedFileUsage[]",
      DeletePending: "bool",
      Hash: "string?",
    },
  },
  { name: "File", primaryKey: "Hash", properties: { Hash: "string?" } },
  {
    name: "RealmNamedFileUsage",
    embedded: true,
    properties: { File: "File", Filename: "string?" },
  },
];

/** Add a set inside a write transaction, with the link back from each beatmap. */
export function createBeatmapSet(realm: Realm, values: object): void {
  // Sets can share a File, which the default mode refuses to create twice.
  const set = realm.create<BeatmapSet>(
    "BeatmapSet",
    values,
    Realm.UpdateMode.Modified,
  );
  for (const map of set.Beatmaps) map.BeatmapSet = set;
}

/** Add sets to the client.realm in a directory, creating the database if needed. */
export function writeBeatmapSets(
  directory: string,
  sets: Iterable<object>,
): void {
  const realm = new Realm({
    path: join(directory, "client.realm"),
    schema,
    schemaVersion: 52,
  });
  try {
    realm.write(() => {
      for (const set of sets) createBeatmapSet(realm, set);
    });
  } finally {
    realm.close();
  }
}
