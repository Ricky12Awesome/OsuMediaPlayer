use super::*;
use crate::artwork::{Blur, BlurStyle};
use gpui::RenderImage;
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

/// The first media file of this kind and extension in the generated library.
pub(super) fn fixture(kind: &str, extension: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/environment");
    let manifest = std::fs::read(root.join("manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    let hash = manifest["songs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|song| &song[kind])
        .find(|file| {
            file["filename"]
                .as_str()
                .is_some_and(|name| name.ends_with(extension))
        })
        .and_then(|file| file["hash"].as_str())
        .unwrap();
    crate::model::media_path(&root, hash).unwrap()
}

fn frame(player: &mut Player, width: u32, height: u32) -> Option<Arc<RenderImage>> {
    let picture = player.video_frame(VideoView {
        width,
        height,
        ..Default::default()
    })?;
    assert!(picture.glass.is_none());
    Some(picture.image)
}

fn wait(player: &mut Player, mut predicate: impl FnMut(&mut Player, Snapshot) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let snapshot = player.tick();
        assert!(snapshot.error.is_none(), "{snapshot:?}");
        if predicate(player, snapshot) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("Timeout: {:?}", player.tick());
}

#[test]
#[ignore = "requires the generated tests/environment fixture and libmpv2"]
fn muted_fixture_playback() {
    let audio = fixture("audio", ".mp3");
    let video = fixture("video", ".mp4");
    let mut player = Player::new(true);
    player.load(&audio, Some(&video), 0.5, 0.0, false);
    let initial = player.tick();
    assert!(!initial.paused);
    assert!(!player.video_visible());
    wait(&mut player, |player, snapshot| {
        let image = frame(player, 96, 64);
        if let Some(image) = image {
            let bytes = image.as_bytes(0).unwrap();
            assert_eq!(bytes.len(), 96 * 64 * 4);
            assert!(bytes.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
            assert!(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[..3] != [0, 0, 0])
            );
            assert!(snapshot.position >= 0.5);
            assert!(player.video_visible());
            return true;
        }
        false
    });
    player.set_paused(true);
    player.seek(3.0);
    wait(&mut player, |player, snapshot| {
        if (snapshot.position - 3.0).abs() > 0.05 {
            return false;
        }
        assert!(snapshot.paused);
        let Sound {
            spectrum,
            waveform: wave,
            ..
        } = player.sound(2048);
        wave.len() == 2048
            && wave.iter().any(|sample| sample.abs() > 0.01)
            && spectrum.len() == 1024
            && spectrum.iter().all(|&bin| (0.0..=1.0).contains(&bin))
            // The fixture contains a 0.14-amplitude 220 Hz sine. At 44.1 kHz this peaks in bin 10.
            && (0.08..0.17).contains(&spectrum[10])
    });
    wait(&mut player, |player, _| {
        let Sound {
            spectrum: bins,
            waveform: samples,
            ..
        } = player.sound(8192);
        samples.len() == 8192 && bins.len() == 4096 && (0.08..0.17).contains(&bins[41])
    });
    player.load(&audio, Some(&video), -2.0, 0.0, false);
    wait(&mut player, |player, _| frame(player, 96, 64).is_some());
    player.set_volume(0.5);
    player.seek(9.5);
    wait(&mut player, |player, snapshot| {
        let _ = frame(player, 96, 64);
        if snapshot.ended {
            assert!(snapshot.paused);
            assert!(!player.video_visible());
        }
        snapshot.ended
    });
    assert!(!player.tick().ended);
    player.seek(1.0);
    wait(&mut player, |player, snapshot| {
        let image = frame(player, 96, 64);
        assert!(snapshot.paused);
        assert!(!snapshot.ended);
        (snapshot.position - 1.0).abs() < 0.05 && image.is_some()
    });
    player.stop();
    assert!(player.tick().paused);
    assert!(frame(&mut player, 96, 64).is_none());
}

#[test]
#[ignore = "requires the generated tests/environment fixture and libmpv2"]
fn switch_original_video_containers_without_restarting_audio() {
    let mut player = Player::new(true);
    player.load(&fixture("audio", ".mp3"), None, 0., 1., true);
    wait(&mut player, |_, state| state.duration > 1. && state.paused);
    for extension in [".mp4", ".avi", ".flv"] {
        let path = fixture("video", extension);
        let metadata = probe::read(&path, true).unwrap();
        assert!(
            metadata.resolution.is_some()
                && metadata.duration.is_some()
                && metadata.codec.is_some()
        );
        player.set_video(Some(&path), 0.);
        wait(&mut player, |player, state| {
            assert!(state.paused && (state.position - 1.).abs() < 0.05);
            frame(player, 160, 90).is_some()
        });
        player.set_video(None, 0.);
        assert!(player.loaded);
        assert!(!player.video_visible());
        assert!(frame(&mut player, 160, 90).is_none());
    }
}

#[test]
#[ignore = "requires the generated tests/environment fixture and libmpv2"]
fn visualizer_tracks_audio_through_video_and_analysis_window_changes() {
    let mut player = Player::new(true);
    // WAV packets in the fixture span multiple display frames.
    let (audio, video) = (fixture("audio", ".wav"), fixture("video", ".flv"));
    player.load(&audio, Some(&video), 0., 0., true);
    wait(&mut player, |player, _| {
        !player.sound(8192).waveform.is_empty()
    });
    player.seek(7.3);
    wait(&mut player, |player, state| {
        let _ = frame(player, 160, 90);
        (state.position - 7.3).abs() < 0.05 && !player.sound(8192).waveform.is_empty()
    });
    let view = VideoView {
        width: 192,
        height: 108,
        cover: true,
        blur: Blur {
            amount: 2.,
            style: BlurStyle::Classic,
            glass: 40.,
            ..Default::default()
        },
    };
    let mut frames = 0;
    let mut previous = Vec::new();
    let mut changed = 0;
    let mut samples = 0;
    player.set_paused(false);
    wait(&mut player, |player, state| {
        if let Some(Picture { image, glass }) = player.video_frame(view) {
            assert_eq!(image.as_bytes(0).unwrap().len(), 192 * 108 * 4);
            assert!(glass.unwrap().size(0).width < image.size(0).width);
            frames += 1;
        }
        let Sound {
            spectrum: bins,
            waveform: wave,
            ..
        } = player.sound(8192);
        assert_eq!(bins.len(), 4096, "lost FFT at {}", state.position);
        assert!(
            wave.iter().any(|v| v.abs() > 0.01),
            "lost signal at {}",
            state.position
        );
        changed += usize::from(wave != previous);
        samples += 1;
        previous = wave;
        state.position >= 8.25
    });
    assert!(frames > 0);
    assert!(
        changed * 2 > samples,
        "only {changed} fresh signals in {samples} samples"
    );
    player.set_paused(true);
    player.seek(0.5);
    wait(&mut player, |player, state| {
        (state.position - 0.5).abs() < 0.05 && !player.sound(8192).waveform.is_empty()
    });
}

#[test]
#[ignore = "requires the generated tests/environment fixture and libmpv2"]
fn a_song_ends_after_its_last_sample_and_stays_at_the_end() {
    let mut player = Player::new(true);
    player.load(&fixture("audio", ".mp3"), None, 0., 9., false);
    let mut started = None;
    wait(&mut player, |_, state| {
        if state.duration > 0. && started.is_none() {
            started = Some((Instant::now(), state.duration - state.position));
        }
        state.ended
    });
    let (start, remaining) = started.unwrap();
    // mpv can report the end while its output still holds a quarter of a second.
    let heard = start.elapsed().as_secs_f64();
    assert!(heard > remaining - 0.1, "heard {heard} of {remaining} s");
    for _ in 0..20 {
        let state = player.tick();
        assert!(state.paused && !state.ended);
        assert_eq!(state.position, state.duration);
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "requires the generated tests/environment fixture and libmpv2"]
fn seeking_never_reports_the_old_position() {
    let mut player = Player::new(true);
    player.load(&fixture("audio", ".mp3"), None, 0., 0., false);
    wait(&mut player, |_, state| state.duration > 0.);
    for target in [8., 1., 6., 3.].into_iter().cycle().take(200) {
        player.seek(target);
        let position = player.tick().position;
        assert!(
            (position - target).abs() < 0.2,
            "{position} instead of {target}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "requires the generated tests/environment fixture and libmpv2"]
fn visualizer_survives_a_seek_during_a_decode() {
    let mut player = Player::new(true);
    player.load(&fixture("audio", ".mp3"), None, 0., 0., true);
    wait(&mut player, |_, state| state.duration > 0.);
    for round in 0..40 {
        // Abandon the first window at a different point of its decode each time.
        player.clear_analysis();
        player.seek(0.5);
        player.sound(2048);
        thread::sleep(Duration::from_micros(round * 200));
        player.seek(9.2);
        wait(&mut player, |player, _| {
            !player.sound(2048).spectrum.is_empty()
        });
    }
}

#[test]
#[ignore = "requires the generated tests/environment fixture and libmpv2"]
fn a_video_appears_with_the_right_frame() {
    // Every image shown while paused must be the one for the paused position.
    let settle = |player: &mut Player| {
        let mut images: Vec<Arc<RenderImage>> = Vec::new();
        let mut settled = None::<Instant>;
        wait(player, |player, _| {
            if let Some(image) = frame(player, 320, 180) {
                images.push(image);
                settled = Some(Instant::now());
            }
            settled.is_some_and(|time| time.elapsed() > Duration::from_millis(150))
        });
        let last = images.last().unwrap().as_bytes(0).unwrap();
        assert!(last.as_chunks::<4>().0.iter().any(|p| p[..3] != [0, 0, 0]));
        for (index, image) in images.iter().enumerate() {
            let image = image.as_bytes(0).unwrap();
            let changed = image.iter().zip(last).filter(|(a, b)| a != b).count();
            assert_eq!(changed, 0, "image {index} of {}", images.len());
        }
    };
    let (audio, video) = (fixture("audio", ".mp3"), fixture("video", ".mp4"));
    let mut player = Player::new(true);
    for _ in 0..4 {
        // The video covers the first five seconds of the audio.
        player.load(&audio, Some(&video), -5., 4.5, true);
        settle(&mut player);
        player.seek(7.);
        wait(&mut player, |player, _| !player.video_visible());
        player.seek(1.);
        settle(&mut player);
    }
}

#[test]
#[ignore = "requires libmpv2"]
fn a_broken_song_outranks_its_broken_video() {
    let dir = tempfile::tempdir().unwrap();
    let broken = dir.path().join("broken");
    std::fs::write(&broken, [0x5a; 4096]).unwrap();
    let mut player = Player::new(true);
    player.load(&broken, Some(&broken), 0., 0., false);
    // Let both failures arrive in the same tick.
    thread::sleep(Duration::from_millis(300));
    let state = player.tick();
    let error = state.error.unwrap();
    assert!(error.fatal && state.paused, "{error:?}");
    player.load(&dir.path().join("missing"), None, 0., 0., false);
    let state = player.tick();
    assert!(state.paused && state.error.unwrap().fatal);
}
