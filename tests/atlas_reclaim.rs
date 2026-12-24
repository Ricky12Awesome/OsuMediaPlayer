// Exercise the vendored poll loop without creating a GPU device.
#[path = "../vendor/gpui_renderer_wgpu/src/reclaim.rs"]
mod reclaim;

use reclaim::ReclaimWorker;
use std::{
    sync::{Arc, atomic::AtomicBool, mpsc},
    thread,
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(3);

#[test]
fn separate_frame_batches_reuse_the_worker_and_shutdown_joins_it() {
    let (tx, rx) = mpsc::channel();
    let worker = ReclaimWorker::start(move || {
        tx.send(thread::current().id()).unwrap();
        true
    })
    .unwrap();

    let submit = || {
        worker.schedule(Arc::new(AtomicBool::new(false)));
        rx.recv_timeout(TIMEOUT).unwrap()
    };
    let first = submit();
    for _ in 0..8 {
        assert_eq!(submit(), first);
    }
    drop(worker);
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

#[test]
fn newer_completion_replaces_pending_frames_and_stop_interrupts_retries() {
    let (tx, rx) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let worker = ReclaimWorker::start(move || {
        tx.send(()).unwrap();
        blocked.recv_timeout(TIMEOUT).unwrap();
        false
    })
    .unwrap();
    worker.schedule(Arc::new(AtomicBool::new(false)));
    rx.recv_timeout(TIMEOUT).unwrap();
    let old = Arc::new(AtomicBool::new(false));
    worker.schedule(old.clone());
    worker.schedule(Arc::new(AtomicBool::new(true)));
    assert_eq!(Arc::strong_count(&old), 1);
    resume.send(()).unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );

    worker.schedule(Arc::new(AtomicBool::new(false)));
    rx.recv_timeout(TIMEOUT).unwrap();
    resume.send(()).unwrap();
    drop(worker);
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}
