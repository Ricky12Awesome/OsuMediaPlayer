# GPUI texture cleanup

This is the renderer crate from [GPUI b3503fcd](https://github.com/zed-industries/gpui/tree/b3503fcd910f715554969a4750b737d0d81e1654/crates/gpui_renderer_wgpu).
The application uses a Cargo patch so the rest of GPUI still comes from the pinned
Git revision. The manifest expands workspace dependencies and omits upstream
development targets. The upstream license is included.

The original renderer starts a new thread whenever GPU cleanup resumes after
the previous poll finished. Video can trigger this once per frame. On NVIDIA
620.85.02 under Wayland, driver cleanup grew to several seconds after a long
playback session.

The change in `src/wgpu_atlas.rs` and `src/reclaim.rs` gives each atlas a lazy
worker that sleeps between batches, keeps only the latest completion flag, and
stops on device replacement or atlas destruction. It uses nonblocking GPU polls.
The application tests exercise the worker with `cargo test --test atlas_reclaim`.

When updating GPUI, refresh this crate from the same revision and check if
upstream now reuses the worker. Once it does, remove the Cargo patch, this
directory, and the standalone worker test and its parking_lot dev dependency.
