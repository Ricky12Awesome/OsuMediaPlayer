// Local GPUI patch: use one sleeping worker per atlas. Repeatedly polling the
// device from new threads leaves NVIDIA with per-thread cleanup at process exit.
use parking_lot::{Condvar, Mutex};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Default)]
struct State {
    pending: Option<Arc<AtomicBool>>,
    stopped: bool,
}

#[derive(Default)]
struct Inbox {
    state: Mutex<State>,
    wake: Condvar,
}

pub(super) struct ReclaimWorker {
    inbox: Arc<Inbox>,
    thread: Option<JoinHandle<()>>,
}

impl ReclaimWorker {
    pub(super) fn start(mut poll: impl FnMut() -> bool + Send + 'static) -> std::io::Result<Self> {
        let inbox = Arc::new(Inbox::default());
        let worker = inbox.clone();
        let thread = thread::Builder::new()
            .name("wgpu-atlas-reclaim".into())
            .spawn(move || {
                let mut state = worker.state.lock();
                while !state.stopped {
                    let Some(done) = state.pending.take() else {
                        worker.wake.wait(&mut state);
                        continue;
                    };
                    let mut delay = Duration::from_millis(16);
                    while !state.stopped && !done.load(Ordering::Acquire) {
                        // New submissions must not keep postponing the first poll.
                        worker.wake.wait_for(&mut state, delay);
                        if state.stopped || done.load(Ordering::Acquire) {
                            break;
                        }
                        drop(state);
                        let finished = poll();
                        state = worker.state.lock();
                        if finished || state.pending.is_some() {
                            break;
                        }
                        delay = (delay * 2).min(Duration::from_millis(250));
                    }
                }
            })?;
        Ok(Self {
            inbox,
            thread: Some(thread),
        })
    }

    pub(super) fn schedule(&self, done: Arc<AtomicBool>) {
        self.inbox.state.lock().pending = Some(done);
        self.inbox.wake.notify_one();
    }
}

impl Drop for ReclaimWorker {
    fn drop(&mut self) {
        self.inbox.state.lock().stopped = true;
        self.inbox.wake.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
