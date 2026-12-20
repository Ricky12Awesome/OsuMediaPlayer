import { execFileSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

process.chdir(fileURLToPath(new URL("../", import.meta.url)));

const { platform, arch } = process;
const product = "OsuMediaPlayer";
const executable = "osu-media-player";
const version = JSON.parse(readFileSync("package.json", "utf8")).version;
const extensions = { linux: "AppImage", win32: "exe", darwin: "dmg" };
const extension = extensions[platform];
if (
  !extension ||
  (arch !== "x64" && !(platform === "darwin" && arch === "arm64"))
) {
  throw new Error(`Unsupported package platform: ${platform}/${arch}`);
}

function run(command, args) {
  execFileSync(command, args, { stdio: "inherit" });
}

run("cargo", ["build", "--locked", "--release"]);

const os = { linux: "linux", win32: "win", darwin: "mac" }[platform];
const filename = `${product}-${os}-${arch}.${extension}`;
const binary = join(
  "target",
  "release",
  executable + (platform === "win32" ? ".exe" : ""),
);
mkdirSync("release", { recursive: true });
const stage = mkdtempSync(join("release", ".native-"));

function copyLicenses(directory) {
  mkdirSync(directory, { recursive: true });
  copyFileSync("LICENSE", join(directory, "LICENSE"));
  for (const name of [
    "GPUI-LICENSE",
    "Lucide-LICENSE",
    "Nunito-LICENSE",
    "Realm-Core-LICENSE",
  ]) {
    copyFileSync(join("native", "assets", name), join(directory, name));
  }
}

try {
  const output = join(stage, filename);
  if (platform === "linux") {
    const appDir = join(stage, `${product}.AppDir`);
    const bin = join(appDir, "usr", "bin");
    mkdirSync(bin, { recursive: true });
    copyFileSync(binary, join(bin, executable));
    copyFileSync("packaging/AppRun", join(appDir, "AppRun"));
    chmodSync(join(appDir, "AppRun"), 0o755);
    copyFileSync(
      "packaging/osu-media-player.desktop",
      join(appDir, "osu-media-player.desktop"),
    );
    copyFileSync(
      "native/assets/icons/Music2.svg",
      join(appDir, "osu-media-player.svg"),
    );
    symlinkSync("osu-media-player.svg", join(appDir, ".DirIcon"));
    copyFileSync(
      "packaging/Runtime requirements.txt",
      join(appDir, "Runtime requirements.txt"),
    );
    copyLicenses(join(appDir, "licenses"));
    run(process.env.APPIMAGETOOL || "appimagetool", [appDir, output]);
  } else if (platform === "win32") {
    copyFileSync(binary, join(stage, `${executable}.exe`));
    copyFileSync(
      "packaging/Runtime requirements.txt",
      join(stage, "Runtime requirements.txt"),
    );
    copyLicenses(join(stage, "licenses"));
    run(process.env.MAKENSIS || "makensis", [
      `/DVERSION=${version}`,
      `/DSTAGE=${join(process.cwd(), stage)}`,
      `/DOUTPUT=${join(process.cwd(), output)}`,
      "packaging/installer.nsi",
    ]);
  } else {
    const image = join(stage, "image");
    const app = join(image, `${product}.app`);
    const macOS = join(app, "Contents", "MacOS");
    mkdirSync(macOS, { recursive: true });
    copyFileSync(binary, join(macOS, executable));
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
    copyFileSync(
      "packaging/Runtime requirements.txt",
      join(image, "Runtime requirements.txt"),
    );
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
  copyFileSync(output, join("release", filename));
  if (platform === "linux") chmodSync(join("release", filename), 0o755);
  console.log(`Created release/${filename}`);
} finally {
  rmSync(stage, { recursive: true, force: true });
}
