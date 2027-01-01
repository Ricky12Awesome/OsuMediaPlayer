import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { basename, dirname, join, resolve } from "node:path";
import { promisify } from "node:util";
import Realm from "realm";
import { writeBeatmapSets } from "./client-model.ts";
import { hashedFilePath } from "./lazer-path.ts";
import { scratchDirectory } from "./scratch-directory.ts";

export type FixtureAsset = { filename: string; hash: string };
export type FixtureMap = {
  name: string;
  stars: number;
  file: FixtureAsset;
  /** Set when it is not the song's. */
  background?: FixtureAsset;
};
export type FixtureSong = {
  title: string;
  color: string;
  audio: FixtureAsset;
  background?: FixtureAsset;
  video?: FixtureAsset;
  storyboard?: FixtureAsset;
  /** The pictures that the storyboard moves. */
  sprites?: FixtureAsset[];
  maps: FixtureMap[];
};

const cases = [
  {
    title: "Coral Circuit",
    color: "coral",
    start: "#ff6b6b",
    end: "#571353",
    audio: "mp3",
    video: "mp4",
    tone: 220,
  },
  {
    title: "Emerald Current",
    color: "emerald",
    start: "#45d483",
    end: "#123d65",
    audio: "ogg",
    video: "avi",
    tone: 330,
  },
  {
    title: "Azure Orbit",
    color: "azure",
    start: "#54aaff",
    end: "#342080",
    audio: "wav",
    video: "flv",
    tone: 440,
  },
] as const;

const audioCodecs = {
  mp3: "libmp3lame -b:a 48k",
  ogg: "libvorbis -q:a 1",
  wav: "pcm_s16le",
};

const environment = resolve("tests/environment");
const staging = scratchDirectory(resolve("tests/.environment-build-"));
const next = join(staging, "environment");

/** Encode a synthetic FFmpeg source. Options are separated by single spaces. */
async function render(
  name: string,
  source: string,
  options: string,
): Promise<Buffer> {
  const path = join(staging, name);
  await promisify(execFile)(process.env.FFMPEG_PATH || "ffmpeg", [
    ..."-v error -y -f lavfi -i".split(" "),
    source,
    ...options.split(" "),
    path,
  ]);
  return readFile(path);
}

async function storeAsset(
  filename: string,
  contents: Buffer | string,
): Promise<FixtureAsset> {
  const hash = createHash("sha256").update(contents).digest("hex");
  const path = hashedFilePath(next, hash);
  await mkdir(dirname(path), { recursive: true });
  await writeFile(path, contents);
  return { filename, hash };
}

const tempo = (index: number) => 110 + index * 20;

/** A map with a note every `step` beats and a highlight in its second half. */
function beatmap(
  audio: string,
  video: string,
  bpm: number,
  step: number,
): string {
  const beat = 60000 / bpm;
  const highlight = Math.round(8 * beat);
  const notes = Array.from(
    { length: Math.floor(9000 / (beat * step)) },
    (_, index) =>
      `${(index * 128) % 512},192,${Math.round(index * beat * step)},1,${index % 8 ? 0 : 4}`,
  );
  return `osu file format v14

[General]
AudioFilename: ${audio}

[Events]
Video,0,"${video}"

[TimingPoints]
0,${beat},4,2,0,100,1,0
${highlight},-100,4,2,0,100,0,1

[HitObjects]
${notes.join("\n")}
`;
}

async function generateSongs(): Promise<FixtureSong[]> {
  const songs: FixtureSong[] = [];
  for (const [index, item] of cases.entries()) {
    const audio = await render(
      `audio.${item.audio}`,
      `aevalsrc=0.14*sin(2*PI*${item.tone}*t)+0.08*sin(2*PI*${item.tone * 1.5}*t):s=22050:d=10`,
      `-ac 1 -c:a ${audioCodecs[item.audio]}`,
    );
    const background = await render(
      "background.png",
      `gradients=s=640x360:c0=${item.start}:c1=${item.end}:x0=0:y0=0:x1=0:y1=359:type=linear`,
      "-frames:v 1 -c:v png -pix_fmt rgb24",
    );
    const video = await render(
      `video.${item.video}`,
      `color=c=${item.start}:s=640x360:r=12:d=10`,
      `-vf hue=h=36*t -an -c:v libx264 -preset veryslow -crf 44 -pix_fmt yuv420p -g 120 -bf ${item.video === "flv" ? 0 : 3}`,
    );

    const prefix = `set-${index + 1}`;
    songs.push({
      title: item.title,
      color: item.color,
      audio: await storeAsset(`${prefix}/audio.${item.audio}`, audio),
      background: await storeAsset(`${prefix}/background.png`, background),
      video: await storeAsset(`${prefix}/video.${item.video}`, video),
      maps: [
        {
          name: "Normal",
          stars: 2 + index,
          file: await storeAsset(
            `${prefix}/map.osu`,
            beatmap(
              `audio.${item.audio}`,
              `video.${item.video}`,
              tempo(index),
              0.5,
            ),
          ),
        },
      ],
    });
  }

  // The second song has a storyboard: a magenta square that turns on its way to the right.
  const [coral, emerald, azure] = songs;
  const square = await render(
    "square.png",
    "color=c=white:s=64x64",
    "-frames:v 1 -c:v png -pix_fmt rgb24",
  );
  emerald.sprites = [await storeAsset("set-2/sb/square.png", square)];
  emerald.storyboard = await storeAsset(
    "set-2/map.osb",
    `[Events]
Sprite,Foreground,Centre,"sb\\square.png",320,240
 C,0,0,,255,0,255
 S,0,0,,2
 M,0,0,10000,160,240,480,240
 L,0,10
  R,0,0,1000,0,6.2831853
`,
  );

  // One set has several difficulties. The hardest has artwork of its own, and the easiest
  // fewer notes.
  const [{ file }] = azure.maps;
  azure.maps = [
    {
      name: "Insane",
      stars: 6,
      file,
      background: { ...coral.background!, filename: "set-3/insane.png" },
    },
    { name: "Hard", stars: 4, file },
    {
      name: "Easy",
      stars: 2,
      file: await storeAsset(
        "set-3/easy.osu",
        beatmap("audio.wav", "video.flv", tempo(2), 2),
      ),
    },
  ];

  // A fourth song covers a map with audio but no art, video, timing or notes.
  songs.push({
    title: "Quiet Sky",
    color: "none",
    audio: { ...songs[0].audio, filename: "set-4/audio.mp3" },
    maps: [
      {
        name: "Normal",
        stars: 5,
        file: await storeAsset(
          "set-4/map.osu",
          "osu file format v14\n\n[General]\nAudioFilename: audio.mp3\n",
        ),
      },
    ],
  });
  return songs;
}

function beatmapSet(song: FixtureSong, index: number): object {
  const added = new Date(Date.UTC(2025, 0, index + 1));
  const files = [song.audio, song.background, song.video, song.storyboard];
  files.push(...(song.sprites ?? []));
  for (const map of song.maps) files.push(map.file, map.background);
  return {
    ID: new Realm.BSON.UUID(),
    OnlineID: 900001 + index,
    DateAdded: added,
    DeletePending: false,
    Files: [...new Set(files)]
      .filter((asset) => asset !== undefined)
      .map(({ filename, hash }) => ({
        Filename: filename,
        File: { Hash: hash },
      })),
    Beatmaps: song.maps.map(({ name, stars, file, background }) => {
      const art = background ?? song.background;
      return {
        ID: new Realm.BSON.UUID(),
        DifficultyName: name,
        Hash: file.hash,
        MD5Hash: createHash("md5")
          .update(`${song.title} ${name}`)
          .digest("hex"),
        Status: 0,
        OnlineID: 900001 + index,
        Length: 10000,
        BPM: tempo(index),
        StarRating: stars,
        LastLocalUpdate: added,
        Metadata: {
          Title: song.title,
          Artist: "Fixture Artist",
          AudioFile: basename(song.audio.filename),
          BackgroundFile: art && basename(art.filename),
          Tags: `fixture ${song.color}`,
        },
      };
    }),
  };
}

const songs = await generateSongs();
writeBeatmapSets(next, songs.map(beatmapSet));
await writeFile(
  join(next, "manifest.json"),
  JSON.stringify({ songs }, null, 2),
);
Realm.shutdown();
// Deleting an environment that a running app holds open can stop halfway. A
// rename either moves all of it or fails and leaves it as it was.
if (existsSync(environment))
  await rename(environment, join(staging, "previous"));
await rename(next, environment);
console.log(`Created ${songs.length} fake songs in ${environment}`);
