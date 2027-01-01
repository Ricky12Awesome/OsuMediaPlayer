# AGENTS.md

## Project goal

OsuMediaPlayer is a Rust and GPUI desktop app for playing music from osu!lazer. Favor clear behavior and a codebase that can be understood quickly. Start with the fewest moving parts that solve the actual problem. Keep existing complexity only when it is required by something concrete, such as Realm ownership, audio and video synchronization, cancellation, or large-song-list rendering.

## Project layout

- `native/main.rs` parses the command line, sets up GPUI, and opens the window. `native/linux.rs` prepares the Linux process first.
- `native/app.rs` and `native/app/` contain the UI: the song list, stage, transport, menus, settings, and shared controls and motion.
- `native/library.rs` and `native/realm/` locate the osu!lazer directory, read `client.realm` through a small C++ bridge to Realm Core, and maintain the saved index.
- `native/query.rs` and `native/query/` contain search, filtering, sorting, and facets. `native/queue.rs` contains playback order and history.
- `native/engine.rs` runs playback on its own thread. `native/player.rs` and `native/player/` wrap libmpv for audio, video frames, analysis, and probing.
- `native/storyboard.rs` and `native/storyboard/` read storyboards, load their images, and draw them with wgpu.
- `native/visualizer.rs` and `native/visualizer/` contain the reading of a map's beats and notes, signal processing, settings, and painting. `native/beatmap.rs` splits beatmap files into sections.
- `native/artwork.rs` decodes and blurs artwork and extracts themes. `native/services.rs` integrates system media controls and Discord.
- `native/prefs.rs` owns persisted preferences and their validation.
- `vendor/gpui_renderer_wgpu/` is a patched GPUI crate. Read its `PATCH.md` before changing it or updating GPUI.
- `scripts/` contains Node.js development tooling: the synthetic test library, packaging, and benchmarks. `tests/` contains tests for those scripts and the vendored renderer patch. The app itself does not use Node.js.
- `packaging/` contains installer and launcher files for each platform.

See [NATIVE.md](NATIVE.md) for build requirements, runtime behavior, and isolated testing.

## Working principles

- Identify the actual requirement before adding abstractions. A direct implementation is usually better than a framework built for its own sake.
- Search for an existing type, helper, control, or cache before creating another one. Extend stable shared code when the behavior belongs there.
- Keep related code together and files focused. Extract a responsibility when a module becomes hard to navigate; avoid both giant catch-all files and one-file-per-function fragmentation.
- Follow the existing Rust and GPUI conventions. Similar features should look and behave alike.
- Keep comments for decisions and constraints. Let clear code explain routine mechanics.
- Treat caches as optional accelerators. A cache miss or cleanup failure should not prevent a valid song list load or playback.

## Library, playback, and threads

- Never write to the osu!lazer directory. Open Realm read-only, with creation and file format upgrades disabled.
- Keep Realm handles inside the reader and pass detached song data to the rest of the app.
- Keep Realm imports, full-song-list queries, image decoding, probing, and file access off the UI thread. Use the library worker, the playback engine thread, or GPUI's background executor.
- Send playback work through the engine's commands instead of calling libmpv from UI code.
- Resolve media files through `model::media_path`, which validates hashes.
- Add cancellation and cleanup for long-running imports, tasks, timers, and temporary files. Ignore results that belong to an earlier song or query.

## UI and performance

- Preserve the virtualized song list. Keep visible rows, thumbnail requests, and image caches bounded instead of building elements for the whole song list.
- Avoid repeated full-song-list work. Reuse query, facet, artwork, and video results where they already apply, and invalidate them when their source data changes.
- Keep high-frequency playback and visualizer updates narrow. Request frames only while something is moving, and release textures and tasks that are no longer shown.
- Reuse the controls in `native/app/controls.rs`, the transitions in `native/app/motion.rs`, and the shared settings rows in `native/app/settings.rs` so equivalent controls do not drift apart.
- Use rem-based sizes through the existing helpers for typography, spacing, and controls that should scale with the interface. Reserve raw pixels for thin borders, measured coordinates, and window sizes.
- Respect reduced motion.
- Avoid reading whole audio or video files into memory. Let libmpv stream them.
- Profile a release build before changing a performance-sensitive path. Check scrolling, artwork and theme changes, playback, and video startup when relevant.

## Code style and organization

- Format with `npm run format`, which runs `cargo fmt` and Prettier.
- Validate untrusted or persisted data, including preferences, imported files, and cached indexes, before using it.
- Keep both GPUI dependencies in `Cargo.toml` on the same revision.
- Do not commit generated output or local data such as `target/`, `release/`, `test-results/`, `node_modules/`, or cache files.

## Tests and verification

Add tests for changed behavior, especially boundary cases and cancellation or cache invalidation paths. Keep Rust unit tests beside the code they cover. Mark tests that need the generated library, libmpv, or a graphics adapter with `#[ignore]` and a reason.

To inspect real tracks in the isolated test app, create the synthetic fixture, then import a bounded number of beatmap sets from an osu!lazer installation:

```sh
npm run test:environment
npm run test:environment:add -- --source "/path/to/osu" --ids '[345678, 3456789, 234789]'
npm run dev:test
```

`--ids` accepts a comma-separated or bracketed list of beatmap or beatmap set online IDs. `--hashes` accepts a list of 32-character MD5 hashes or stored 64-character hashes for beatmaps or sets. Quote bracketed lists in the shell; the flags can be repeated or combined, and matching sets are imported once. For example, `--hashes '["0123456789abcdef0123456789abcdef", "abcdef0123456789abcdef0123456789"]'`. `--query "track title"` can also match title or artist without case sensitivity. With no ID, hash, or query, the command adds the five most recently added sets; `--limit` changes that bound (maximum 100). Explicit ID or hash lists import all matches unless `--limit` is supplied.

`--source` may be omitted to use the platform's default osu!lazer directory; `storage.ini` redirects are followed. The import copies each selected set's hashed files and song metadata into `tests/environment/`, skips sets already present, and only reads the installed directory. Stop the test app before importing. The added data is local and ignored by Git. `npm run dev:test` reuses this environment by default, creating it on first run. Use `npm run dev:test -- --clean` to rebuild it. `npm run test:environment`, `npm run test:e2e`, and `npm run test:scripts` also rebuild the synthetic fixture and discard imported tracks.

Run the check that matches most changes:

```sh
npm test
```

Also use these when applicable:

- `npm run build` for release-only behavior, dependency, or packaging changes.
- `npm run test:e2e` for UI, playback, or library changes. It needs FFmpeg, libmpv, and a Vulkan adapter on Linux.
- `npm run typecheck` and `npm run test:scripts` for changes under `scripts/` or their tests.
- `npm run benchmark` for library import, index, or query performance changes.

Review the diff after formatting and keep each change narrowly scoped. Do not modify `README.md` unless the task explicitly requests it. If a change deserves README documentation, tell the developer exactly what should be added and where.
