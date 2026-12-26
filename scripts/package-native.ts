import { execFileSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  mkdirSync,
  readFileSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { scratchDirectory } from "./scratch-directory.ts";

// The release workflow runs this without installing node_modules, so it can
// only import Node.js modules and other scripts that do the same.
process.chdir(fileURLToPath(new URL("../", import.meta.url)));

const product = "OsuMediaPlayer";
const executable = "osu-media-player";
const requirements = "packaging/Runtime requirements.txt";
const { version } = JSON.parse(readFileSync("package.json", "utf8"));

const packages: Record<
  string,
  { filename: string; build: (output: string) => void } | undefined
> = {
  "linux-x64": { filename: `${product}-linux-x64.AppImage`, build: appImage },
  "win32-x64": { filename: `${product}-win-x64.exe`, build: installer },
  "darwin-x64": { filename: `${product}-mac-x64.dmg`, build: diskImage },
  "darwin-arm64": { filename: `${product}-mac-arm64.dmg`, build: diskImage },
};
const target = packages[`${process.platform}-${process.arch}`];
if (!target)
  throw new Error(
    `Unsupported package platform: ${process.platform}/${process.arch}`,
  );

run("cargo", ["build", "--locked", "--release"]);

const built = join(process.env.CARGO_TARGET_DIR || "target", "release");
mkdirSync("release", { recursive: true });
const stage = scratchDirectory(join("release", ".native-"));
const output = join(stage, target.filename);
target.build(output);
copyFileSync(output, join("release", target.filename));
console.log(`Created release/${target.filename}`);

function run(command: string, args: string[]) {
  execFileSync(command, args, { stdio: "inherit" });
}

/** Copy files into a directory under their own names. */
function copyInto(directory: string, ...files: string[]) {
  mkdirSync(directory, { recursive: true });
  for (const file of files) copyFileSync(file, join(directory, basename(file)));
}

// packaging/installer.nsi lists the same files for the uninstaller.
function copyLicenses(directory: string) {
  copyInto(
    directory,
    "LICENSE",
    "native/assets/GPUI-LICENSE",
    "native/assets/Lucide-LICENSE",
    "native/assets/Nunito-LICENSE",
    "native/assets/Realm-Core-LICENSE",
  );
}

function appImage(output: string) {
  const appDir = join(stage, `${product}.AppDir`);
  copyInto(join(appDir, "usr", "bin"), join(built, executable));
  copyInto(
    appDir,
    "packaging/AppRun",
    "packaging/osu-media-player.desktop",
    requirements,
  );
  chmodSync(join(appDir, "AppRun"), 0o755);
  copyFileSync(
    "native/assets/icons/Music2.svg",
    join(appDir, "osu-media-player.svg"),
  );
  symlinkSync("osu-media-player.svg", join(appDir, ".DirIcon"));
  copyLicenses(join(appDir, "licenses"));
  run(process.env.APPIMAGETOOL || "appimagetool", [appDir, output]);
}

function installer(output: string) {
  copyInto(stage, join(built, `${executable}.exe`), requirements);
  copyLicenses(join(stage, "licenses"));
  run(process.env.MAKENSIS || "makensis", [
    `/DVERSION=${version}`,
    `/DSTAGE=${resolve(stage)}`,
    `/DOUTPUT=${resolve(output)}`,
    "packaging/installer.nsi",
  ]);
}

function diskImage(output: string) {
  const image = join(stage, "image");
  const app = join(image, `${product}.app`);
  const macOS = join(app, "Contents", "MacOS");
  copyInto(macOS, join(built, executable));
  copyFileSync("packaging/macos-launcher", join(macOS, product));
  chmodSync(join(macOS, product), 0o755);
  writeFileSync(
    join(app, "Contents", "Info.plist"),
    readFileSync("packaging/Info.plist", "utf8").replaceAll(
      "@VERSION@",
      version,
    ),
  );
  copyLicenses(join(app, "Contents", "Resources", "licenses"));
  copyInto(image, requirements);
  symlinkSync("/Applications", join(image, "Applications"));
  run("codesign", ["--force", "--sign", "-", join(macOS, executable)]);
  run("codesign", ["--force", "--sign", "-", app]);
  run("hdiutil", [
    "create",
    "-volname",
    product,
    "-srcfolder",
    image,
    "-format",
    "UDZO",
    output,
  ]);
}
