import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { _electron as electron } from "playwright";

const installPath = resolve("tests/environment");
const manifest = JSON.parse(
  await readFile(join(installPath, "manifest.json"), "utf8"),
);
const userData = await mkdtemp(join(tmpdir(), "osu-media-player-e2e-"));
let app;
try {
  const electronEnv = {
    ...process.env,
    OSU_MEDIA_PLAYER_OFFSCREEN_TEST: "1",
    OSU_MEDIA_PLAYER_TEST_INSTALL_PATH: installPath,
    OSU_MEDIA_PLAYER_TEST_USER_DATA: userData,
    OSU_MEDIA_PLAYER_TEST_VIEWER: "0",
  };
  if (process.platform === "linux") {
    delete electronEnv.DISPLAY;
    delete electronEnv.WAYLAND_DISPLAY;
    electronEnv.PULSE_SERVER = "unix:/nonexistent";
    electronEnv.XDG_SESSION_TYPE = "tty";
  }
  delete electronEnv.ELECTRON_RUN_AS_NODE;
  delete electronEnv.ELECTRON_RENDERER_URL;
  app = await electron.launch({
    args: [
      ".",
      "--no-sandbox",
      "--mute-audio",
      ...(process.platform === "linux" ? ["--ozone-platform=headless"] : []),
    ],
    env: electronEnv,
  });
  const page = await app.firstWindow();
  assert.deepEqual(
    await app.evaluate(({ BrowserWindow, app }) => {
      const window = BrowserWindow.getAllWindows()[0];
      return {
        offscreen: window.webContents.isOffscreen(),
        visible: window.isVisible(),
        audioMuted: window.webContents.isAudioMuted(),
        userData: app.getPath("userData"),
      };
    }),
    { offscreen: true, visible: false, audioMuted: true, userData },
  );
  assert.equal(await page.evaluate(() => typeof window.require), "undefined");
  await page.waitForSelector(".app-shell");
  await page.waitForFunction(
    (count) =>
      document
        .querySelector(".song-list-footer")
        ?.textContent?.includes(`${count} songs in your song list`),
    manifest.songs.length,
  );

  await page.waitForSelector(".hero-video.is-active");
  async function capture(name) {
    await page.mouse.move(10, 10);
    await page.waitForTimeout(450);
    await page.screenshot({ path: "test-results/" + name + "-reference.png" });
  }
  await capture("player");
  if (process.platform === "linux") {
    // Sum proportional set sizes so shared libraries are not counted once per process.
    const pids = await app.evaluate(({ app }) =>
      app.getAppMetrics().map(({ pid }) => pid),
    );
    const kib = await Promise.all(
      pids.map(async (pid) => {
        const text = await readFile(`/proc/${pid}/smaps_rollup`, "utf8").catch(
          () => "",
        );
        return Number(text.match(/^Pss:\s+(\d+)/m)?.[1]);
      }),
    );
    if (kib.length && kib.every(Number.isFinite)) {
      console.log(
        `Electron offscreen player PSS across ${pids.length} processes: ${(kib.reduce((a, b) => a + b) / 1024).toFixed(1)} MiB`,
      );
    }
  }
  await page
    .getByRole("button", { name: "Show settings", exact: true })
    .click();
  await capture("settings");
  await page.locator(".panel-tab").nth(1).click();
  await capture("visualizer");
  await page.locator(".facet-picker-trigger").first().click();
  await capture("tags");
  const tag = page
    .locator(".facet-picker-viewport .facet-picker-option")
    .first();
  await tag.click();
  await capture("tags-selected");
  await tag.click();
  await page.keyboard.press("Escape");
  await page.locator(".facet-picker-trigger").last().click();
  await capture("collections");
  await page.keyboard.press("Escape");
  await page.locator(".sort-picker-trigger").click();
  await capture("sort");
  await page.locator(".sort-picker-trigger").click();
  await page
    .getByRole("button", { name: "Hide settings", exact: true })
    .click();
  await page.locator(".song-row").nth(1).click({ button: "right" });
  await capture("context");
  await page.locator(".song-context-parent").first().hover();
  await capture("context-copy");
  await page.locator(".song-context-parent").last().hover();
  await capture("context-open");
  await page.keyboard.press("Escape");
  await page
    .getByRole("button", { name: "Keyboard shortcuts", exact: true })
    .click();
  await capture("shortcuts");
  await page.keyboard.press("Escape");
  await page.keyboard.press("i");
  await capture("debug");
  await page.keyboard.press("i");
  await app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].setContentSize(390, 730),
  );
  await capture("small");
  await page
    .getByRole("button", { name: "Show settings", exact: true })
    .click();
  await page.waitForTimeout(300);
  await app.close();
  app = undefined;
  execFileSync(
    "cargo",
    [
      "test",
      "--locked",
      "--release",
      "--",
      "--include-ignored",
      "--test-threads=1",
      "--nocapture",
      "render_fixture",
      "interact_with_player",
      "control_feedback_and_panel_motion",
      "electron_fixture_import",
    ],
    {
      stdio: "inherit",
      env: {
        ...electronEnv,
        OMP_FAKE_ELECTRON: userData,
        OMP_COMPARE_REFERENCE: "1",
      },
    },
  );
} finally {
  await app?.close();
  await rm(userData, { recursive: true, force: true });
}
