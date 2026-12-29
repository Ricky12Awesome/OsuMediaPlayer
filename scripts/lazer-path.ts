import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { isAbsolute, join, win32 } from "node:path";

export const isAssetHash = (hash: string): boolean =>
  /^[a-f\d]{64}$/i.test(hash);

export function hashedFilePath(installPath: string, hash: string): string {
  if (!isAssetHash(hash)) throw new Error("Invalid asset hash");
  const lower = hash.toLowerCase();
  return join(
    installPath,
    "files",
    lower.slice(0, 1),
    lower.slice(0, 2),
    lower,
  );
}

export function defaultLazerInstallPath(
  platform: string = process.platform,
  home = homedir(),
  appData = process.env.APPDATA,
  dataHome = process.env.XDG_DATA_HOME,
): string {
  switch (platform) {
    case "win32":
      return win32.join(
        appData || win32.join(home, "AppData", "Roaming"),
        "osu",
      );
    case "darwin":
      return join(home, "Library", "Application Support", "osu");
    case "linux":
      return join(
        dataHome && isAbsolute(dataHome)
          ? dataHome
          : join(home, ".local", "share"),
        "osu",
      );
    default:
      throw new Error(`Unsupported platform: ${platform}`);
  }
}

/** Follow the redirect that osu!lazer writes when its data directory is moved. */
export async function resolveLazerInstallPath(
  requestedPath: string,
): Promise<string> {
  const config = join(requestedPath, "storage.ini");
  let contents: string;
  try {
    contents = await readFile(config, "utf8");
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT")
      return requestedPath;
    throw error;
  }
  const fullPath = /^\s*FullPath[ \t]*=[ \t]*(.*?)[ \t]*$/m.exec(contents)?.[1];
  // osu!lazer leaves this blank after its location is reset to the default.
  if (!fullPath) return requestedPath;
  if (!isAbsolute(fullPath))
    throw new Error(`FullPath in ${config} must be an absolute path.`);
  return fullPath;
}
