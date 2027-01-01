//! Loads the images that a storyboard is about to show, and forgets those it is done with.
use super::{
    Source,
    gpu::{Texture, Uploader},
    scene::Sprite,
};
use crate::{artwork, model::media_path};
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle, Thread},
};

/// How far ahead images load, in milliseconds.
const AHEAD: f32 = 6000.0;
/// What still loads when memory is short.
const SOON: f32 = 1000.0;
/// How often to look for images that come up next.
const INTERVAL: f32 = 500.0;
/// Some storyboards are whole videos of large images.
const MAX_BYTES: u64 = 512 << 20;

pub(super) struct Images {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    workers: Vec<JoinHandle<()>>,
    /// In the order of the source's images, followed by the background.
    slots: Vec<Slot>,
    bytes: u64,
    planned: Option<f32>,
}

#[derive(Default)]
enum Slot {
    #[default]
    Missing,
    Ready(Texture),
    Broken,
}

#[derive(Default)]
struct Queue {
    /// The most urgent one comes last.
    next: Vec<u32>,
    loading: Vec<u32>,
    loaded: Vec<(u32, Option<Texture>)>,
    closed: bool,
}

impl Images {
    /// Wakes the current thread for every image that arrives.
    pub fn new(source: &Arc<Source>, uploader: &Uploader) -> std::io::Result<Self> {
        let mut images = Self {
            queue: Arc::default(),
            workers: Vec::new(),
            slots: (0..=source.images.len()).map(|_| Slot::Missing).collect(),
            bytes: 0,
            planned: None,
        };
        let cores = thread::available_parallelism().map_or(1, usize::from);
        for _ in 0..(cores / 2).clamp(1, 4) {
            let (source, uploader) = (source.clone(), uploader.clone());
            let (queue, owner) = (images.queue.clone(), thread::current());
            let worker = thread::Builder::new()
                .name("storyboard-images".into())
                .spawn(move || load(&source, &uploader, &queue, &owner))?;
            images.workers.push(worker);
        }
        Ok(images)
    }

    /// The background's place among the images.
    pub fn background(&self) -> u32 {
        self.slots.len() as u32 - 1
    }

    pub fn get(&self, image: u32) -> Option<&Texture> {
        match &self.slots[image as usize] {
            Slot::Ready(texture) => Some(texture),
            _ => None,
        }
    }

    /// Whether the image can still arrive.
    pub fn is_missing(&self, image: u32) -> bool {
        matches!(self.slots[image as usize], Slot::Missing)
    }

    /// Takes in what has loaded and decides what comes next.
    pub fn update(&mut self, sprites: &[Sprite], time: f32) {
        let loaded = std::mem::take(&mut self.queue.0.lock().unwrap().loaded);
        for (image, texture) in loaded {
            self.bytes += texture.as_ref().map_or(0, |texture| texture.bytes);
            self.slots[image as usize] = texture.map_or(Slot::Broken, Slot::Ready);
            if self.bytes > MAX_BYTES {
                self.planned = None;
            }
        }
        let planned = self.planned.map(|start| start..start + INTERVAL);
        if planned.is_none_or(|planned| !planned.contains(&time)) {
            self.planned = Some(time);
            self.plan(sprites, time);
        }
    }

    fn plan(&mut self, sprites: &[Sprite], time: f32) {
        let mut wanted = HashMap::from([(self.background(), time)]);
        for sprite in sprites {
            sprite.images(&(time..time + AHEAD), |image, start| {
                let first = wanted.entry(image).or_insert(start);
                *first = first.min(start);
            });
        }
        if self.bytes > MAX_BYTES {
            for (image, slot) in self.slots.iter_mut().enumerate() {
                if let Slot::Ready(texture) = slot
                    && !wanted.contains_key(&(image as u32))
                {
                    self.bytes -= texture.bytes;
                    *slot = Slot::Missing;
                }
            }
        }
        let limit = time + if self.bytes > MAX_BYTES { SOON } else { AHEAD };
        let mut next: Vec<_> = wanted
            .into_iter()
            .filter(|(image, start)| *start < limit && self.is_missing(*image))
            .collect();
        next.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (queue, work) = &*self.queue;
        let mut queue = queue.lock().unwrap();
        queue.next = next.into_iter().map(|(image, _)| image).collect();
        let Queue { next, loading, .. } = &mut *queue;
        next.retain(|image| !loading.contains(image));
        work.notify_all();
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        // A worker that panicked has already closed its part of the queue.
        let (queue, work) = &*self.queue;
        queue.lock().unwrap().closed = true;
        work.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn load(source: &Source, uploader: &Uploader, queue: &(Mutex<Queue>, Condvar), owner: &Thread) {
    let (queue, work) = queue;
    loop {
        let image = {
            let mut queue = queue.lock().unwrap();
            loop {
                if queue.closed {
                    return;
                }
                if let Some(image) = queue.next.pop() {
                    queue.loading.push(image);
                    break image;
                }
                queue = work.wait(queue).unwrap();
            }
        };
        let asset = source.images.get(image as usize);
        let texture = asset
            .or(source.background.as_ref())
            .and_then(|asset| media_path(&source.root, &asset.hash))
            .and_then(|path| artwork::premultiplied(&path))
            .and_then(|pixels| uploader.upload(pixels));
        let mut queue = queue.lock().unwrap();
        queue.loading.retain(|loading| *loading != image);
        queue.loaded.push((image, texture));
        owner.unpark();
    }
}
