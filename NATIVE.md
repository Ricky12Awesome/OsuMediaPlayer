# Native OsuMediaPlayer

The default player and distribution packages use Rust and GPUI. Both GPUI dependencies point to the same Git revision in [Cargo.toml](Cargo.toml). The lockfile pins the resolved sources. The Electron implementation remains available to developers as a reference for compatibility tests.

## Build and run

Use stable Rust with Cargo, a C++17 compiler, Git, CMake 3.18 or newer and the platform build prerequisites. The first build fetches GPUI and Realm Core. To supply Realm Core locally, set `OSU_REALM_CORE_SOURCE` to a checkout of the revision pinned in [CMakeLists.txt](native/realm/CMakeLists.txt).

On Ubuntu 24.04, install the build and runtime dependencies and a Vulkan driver for your GPU. For a Mesa system, use

```sh
sudo apt-get install build-essential git cmake pkg-config zlib1g-dev libfontconfig-dev \
  libwayland-dev libx11-xcb-dev libxcb-randr0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libdbus-1-dev libmpv2 libvulkan1 \
  mesa-vulkan-drivers fonts-dejavu-core
cargo build --locked --release
```

Run `target/release/osu-media-player` for normal desktop use. Windows builds use the MSVC toolchain. macOS builds require Xcode command line tools. See the [runtime requirements](packaging/Runtime%20requirements.txt) for the libmpv installation on each platform. Copying original media to the clipboard on Linux requires `wl-copy` on Wayland or `xclip` on X11.

With Node.js 22 or later, `npm run dev` runs the native debug build, `npm run build` produces the release binary and `npm run package` creates the platform installer in `release/`. Linux packaging uses appimagetool, Windows uses NSIS, and macOS uses codesign and hdiutil. The release workflow records the build dependencies and tool versions.

## Library and settings

The player looks for osu!lazer in its default location. Choose the data directory containing `client.realm` and `files/` or a directory whose `storage.ini` points to the data directory. Use **Refresh song list** after installing new maps.

A library worker opens a Realm Core read transaction with creation and file format upgrades disabled. A C ABI callback passes binary records in memory. Rust borrows strings during the call and keeps detached song data. Slower imports publish intermediate results, sharing unchanged songs with the UI. A versioned, replaceable index lives under `OsuMediaPlayer/native-index` in the OS cache directory.

Preferences live under `OsuMediaPlayer/player.json` in the OS configuration directory. If the file is missing, the player tries to import the packaged Electron app's local storage from a private temporary copy limited to 64 MiB. Close the older app before first launch for a consistent snapshot. The original database stays untouched. Favorites and visualizer JSON files can also be imported through Settings.

The audio clock drives a separate local libmpv video decoder, including map offsets. No converted video files or HLS server are needed. The visualizer uses a separate mono PCM decode in bounded eight-second windows in a temporary directory. The worker drops these files when analysis ends. The runtime uses the system libmpv client API version 2.

## Isolated testing

Install the Node development dependencies with `npm ci` and install FFmpeg for generating synthetic audio and video. The synthetic library is separate from your osu! installation.

```sh
npm run test:environment
cargo run --locked --release -- --headless --mute --library tests/environment --cache-dir test-results/index
npm test
npm run test:e2e
npm run test:parity
npm run benchmark
```

- `--headless` requires `--library`. It imports the library, builds or reuses the cache, orders songs, counts facets and exits without a display or audio device. It does not measure the first rendered frame.
- `--library` skips the user's preferences and disables system media and Discord integrations. Use `--cache-dir` to isolate the index too. `--mute` uses libmpv's null audio output.
- `npm run dev:test -- --headless --mute` reuses the isolated library, including any locally added test tracks. The environment generator, end-to-end suite, parity suite and reference tests rebuild the fixture and discard additions.
- `npm run test:e2e` runs the Rust suite with the generated fixture, muted playback and GPUI's offscreen renderer. A Vulkan adapter is needed on Linux. The release workflow shows how to select Mesa software Vulkan.
- `npm run test:parity` builds the Electron reference, verifies that the window stays hidden and muted, then compares eight states with offscreen GPUI screenshots in `test-results/`. It also exercises inputs and imports a temporary Electron profile. The GPUI screenshot harness requests reduced motion to capture settled states. Pixel errors are measurements, not assertions of identical rendering. Linux PSS samples cover Electron's reported app processes and the Rust test process. Different rendering backends, test harnesses and GPU allocations affect the comparison.
- `npm run benchmark` measures nine new release processes with fresh and saved indexes for each synthetic library. The filesystem cache remains warm. Pass alternate sizes with `npm run benchmark -- 3000 25000`. The synthetic data models single-difficulty sets and does not reproduce the I/O cost of reading a real library's video offsets.

The comparison covers a sample of the UI. Font shaping, modal backdrops, blur, visualizer glow, animation timing and some locale-sensitive sort ties can differ. The debug widget omits converted-video fields. Actual window presentation, audible playback and desktop service integration require platform testing.
