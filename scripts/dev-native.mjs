import { existsSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";

function run(command, args) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

const library = resolve("tests/environment");
const args = process.argv.slice(2);
if (args.includes("--clean") || !existsSync(resolve(library, "client.realm"))) {
  run(process.execPath, [
    "--import",
    "tsx",
    "scripts/create-test-environment.ts",
  ]);
}
run("cargo", [
  "run",
  "--locked",
  "--",
  "--library",
  library,
  "--cache-dir",
  resolve(library, "native-cache"),
  ...args.filter((arg) => arg !== "--clean"),
]);
