import Realm from "realm";
import { join } from "node:path";
import { Schema } from "../src/shared/client-model";

export function writeStreamingFixture(
  directory: string,
  songCount: number,
): void {
  const fixture = new Realm({
    path: join(directory, "client.realm"),
    schema: Schema,
    schemaVersion: 52,
  });
  try {
    fixture.write(() => {
      for (let i = 0; i < songCount; i++) {
        const set = fixture.create("BeatmapSet", {
          ID: new Realm.BSON.UUID(),
          OnlineID: i + 1,
          DateAdded: new Date("2025-01-01T00:00:00Z"),
          Status: 0,
          DeletePending: false,
          Protected: false,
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
              Hidden: false,
              EndTimeObjectCount: 0,
              TotalObjectCount: 0,
              BeatDivisor: 4,
              Length: 60000,
              BPM: i % 200,
              StarRating: i % 10,
              LastLocalUpdate: new Date("2025-01-01T00:00:00Z"),
              Metadata: {
                PreviewTime: 0,
                Title: `Song ${String(i).padStart(5, "0")}`,
                Artist: "Artist",
                AudioFile: "song.mp3",
              },
            },
          ],
        }) as unknown as { Beatmaps: { BeatmapSet: unknown }[] };
        set.Beatmaps[0].BeatmapSet = set;
      }
    });
  } finally {
    fixture.close();
  }
}
