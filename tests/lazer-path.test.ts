import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import {
  defaultLazerInstallPath,
  hashedFilePath,
  isAssetHash,
  resolveLazerInstallPath,
} from "../scripts/lazer-path.ts";

test("default lazer paths cover all supported platforms", () => {
  assert.equal(
    defaultLazerInstallPath("linux", "/home/player", undefined, ""),
    "/home/player/.local/share/osu",
  );
  assert.equal(
    defaultLazerInstallPath("linux", "/home/player", undefined, "relative"),
    "/home/player/.local/share/osu",
  );
  assert.equal(
    defaultLazerInstallPath("linux", "/home/player", undefined, "/data"),
    "/data/osu",
  );
  assert.equal(
    defaultLazerInstallPath("darwin", "/Users/player"),
    "/Users/player/Library/Application Support/osu",
  );
  assert.equal(
    defaultLazerInstallPath("win32", "C:\\Users\\player", "D:\\Roaming"),
    "D:\\Roaming\\osu",
  );
});

test("storage.ini redirects storage, may be blank and rejects relative paths", async () => {
  const directory = await mkdtemp(join(tmpdir(), "osu-path-"));
  try {
    assert.equal(await resolveLazerInstallPath(directory), directory);
    await writeFile(
      join(directory, "storage.ini"),
      `\uFEFF# config\r\nFullPath = ${directory}/custom songs\r\n`,
    );
    assert.equal(
      await resolveLazerInstallPath(directory),
      `${directory}/custom songs`,
    );
    await writeFile(
      join(directory, "storage.ini"),
      "FullPath = \r\nOther = /elsewhere\r\n",
    );
    assert.equal(await resolveLazerInstallPath(directory), directory);
    await writeFile(join(directory, "storage.ini"), "FullPath = ../relative");
    await assert.rejects(resolveLazerInstallPath(directory), /absolute/);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});

test("hashed paths use normalized hashes and reject anything else", () => {
  const hash = "0123456789abcdef".repeat(4);
  assert.equal(isAssetHash(hash), true);
  assert.equal(
    hashedFilePath("/osu", hash.toUpperCase()),
    join("/osu", "files", "0", "01", hash),
  );
  assert.throws(() => hashedFilePath("/osu", "../escape"), /Invalid/);
});
