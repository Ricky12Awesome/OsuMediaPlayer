use crate::prefs::Repeat;
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone, Copy)]
struct Entry {
    index: usize,
    at: usize,
    manual: bool,
}

#[derive(Default)]
pub struct Queue {
    // The query active at selection time determines playback order even after filtering.
    order: Arc<Vec<usize>>,
    at: usize,
    trail: Vec<Entry>,
    cursor: usize,
    history: Vec<usize>,
    history_position: usize,
    pub pending: VecDeque<usize>,
}

impl Queue {
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn select(&mut self, order: Arc<Vec<usize>>, at: usize) {
        self.order = order;
        self.at = at.min(self.order.len().saturating_sub(1));
        self.trail.clear();
        self.reset_history();
    }

    // An early selection can start playing while Realm is still reading. Keep the
    // same song and history if newly arrived songs move its position in the sort.
    pub fn grow(&mut self, previous: &Arc<Vec<usize>>, order: &Arc<Vec<usize>>) {
        if !Arc::ptr_eq(&self.order, previous) || previous.is_empty() {
            return;
        }
        let positions: std::collections::HashMap<_, _> =
            order.iter().enumerate().map(|(i, &s)| (s, i)).collect();
        let updated = |at: usize| positions.get(&previous[at]).copied();
        let Some(at) = updated(self.at) else {
            return;
        };
        self.at = at;
        for entry in &mut self.trail {
            entry.at = updated(entry.at).unwrap_or(at);
        }
        for old in &mut self.history {
            *old = updated(*old).unwrap_or(at);
        }
        self.order = order.clone();
    }

    fn reset_history(&mut self) {
        self.history.clear();
        self.history.push(self.at);
        self.history_position = 0;
    }

    // F2 and shuffle share history. F2 always rolls a fresh choice on forward
    // navigation, whereas Next replays the existing forward history first.
    fn history_step(&mut self, back: bool, fresh: bool) -> Option<usize> {
        if self.history.get(self.history_position) != Some(&self.at) {
            self.history_position = self
                .history
                .iter()
                .rposition(|at| *at == self.at)
                .unwrap_or_else(|| {
                    self.history.push(self.at);
                    self.history.len() - 1
                });
        }
        if back {
            self.history_position = self.history_position.checked_sub(1)?;
        } else {
            if fresh || self.history_position + 1 == self.history.len() {
                let next = random_other(self.at, self.order.len())?;
                self.history.truncate(self.history_position + 1);
                self.history.push(next);
            }
            self.history_position += 1;
        }
        Some(self.history[self.history_position])
    }

    pub fn random(&mut self, back: bool) -> Option<usize> {
        self.at = self.history_step(back, true)?;
        self.trail.clear();
        self.order.get(self.at).copied()
    }

    pub fn step(
        &mut self,
        back: bool,
        shuffle: bool,
        repeat: Repeat,
        ended: bool,
    ) -> Option<usize> {
        let n = self.order.len();
        let current = *self.order.get(self.at)?;
        if ended && repeat == Repeat::One {
            return Some(self.trail.get(self.cursor).map_or(current, |e| e.index));
        }
        if !back && let Some(index) = self.pending.pop_front() {
            if self.trail.is_empty() {
                self.trail.push(Entry {
                    index: current,
                    at: self.at,
                    manual: false,
                });
                self.cursor = 0;
            }
            self.trail.truncate(self.cursor + 1);
            self.trail.push(Entry {
                index,
                at: self.at,
                manual: true,
            });
            self.cursor += 1;
            return Some(index);
        }
        if !self.trail.is_empty()
            && (if back {
                self.cursor > 0
            } else {
                self.cursor + 1 < self.trail.len()
            })
        {
            self.cursor = if back {
                self.cursor - 1
            } else {
                self.cursor + 1
            };
            let entry = self.trail[self.cursor];
            self.at = entry.at;
            return Some(entry.index);
        }
        let shuffled = if shuffle && n > 1 {
            self.history_step(back, false)
        } else {
            None
        };
        self.at = if let Some(at) = shuffled {
            at
        } else if shuffle && n > 1 {
            random_other(self.at, n)?
        } else if back && self.at > 0 {
            self.at - 1
        } else if !back && self.at + 1 < n {
            self.at + 1
        } else if repeat == Repeat::All {
            if back { n - 1 } else { 0 }
        } else {
            return None;
        };
        if shuffled.is_none() {
            self.reset_history();
        }
        let index = self.order[self.at];
        if !back && self.trail.get(self.cursor).is_some_and(|e| e.manual) {
            self.trail.push(Entry {
                index,
                at: self.at,
                manual: false,
            });
            self.cursor += 1;
        } else {
            self.trail.clear();
        }
        Some(index)
    }
}

fn random_other(at: usize, n: usize) -> Option<usize> {
    match n {
        0 => None,
        1 => Some(0),
        _ => {
            let i = rand::random_range(0..n - 1);
            Some(if i >= at { i + 1 } else { i })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_and_history_do_not_disrupt_filtered_order() {
        let mut q = Queue::default();
        q.select(Arc::new(vec![5, 7]), 0);
        q.pending.extend([4, 4]);
        assert_eq!(q.step(false, false, Repeat::One, true), Some(5));
        for i in [4, 4, 7] {
            assert_eq!(q.step(false, false, Repeat::Off, false), Some(i));
        }
        assert_eq!(q.step(false, false, Repeat::Off, true), None);
        assert_eq!(q.step(true, false, Repeat::Off, false), Some(4));
        assert_eq!(q.step(false, false, Repeat::One, true), Some(4));
        assert_eq!(q.step(false, false, Repeat::Off, false), Some(7));
        assert_eq!(q.step(false, false, Repeat::All, true), Some(5));
    }
    #[test]
    fn streaming_growth_keeps_the_playing_song_and_pending_history() {
        let mut q = Queue::default();
        let early = Arc::new(vec![0, 1]);
        q.select(early.clone(), 0);
        q.pending.push_back(8);
        assert_eq!(q.step(false, false, Repeat::Off, false), Some(8));
        q.grow(&early, &Arc::new(vec![2, 0, 3, 1]));
        assert_eq!(q.step(false, false, Repeat::Off, false), Some(3));
        assert_eq!(q.step(true, false, Repeat::Off, false), Some(8));
        assert_eq!(q.step(true, false, Repeat::Off, false), Some(0));
    }
    #[test]
    fn random_and_shuffle_share_history() {
        let mut q = Queue::default();
        assert_eq!(q.random(false), None);
        q.select(Arc::new(vec![4]), 0);
        assert_eq!(q.random(false), Some(4));
        assert_eq!(q.step(false, true, Repeat::Off, true), None);
        q.select(Arc::new(vec![0, 1, 2]), 0);
        let first = q.random(false).unwrap();
        assert_ne!(first, 0);
        assert_eq!(q.random(true), Some(0));
        assert_eq!(q.random(true), None);
        assert_eq!(q.step(false, true, Repeat::Off, false), Some(first));
        assert_eq!(q.step(true, true, Repeat::Off, false), Some(0));
        q.random(false);
        assert_eq!(q.history.len(), 2);
    }
    #[test]
    fn ordinary_navigation_discards_manual_trail_after_rejoining_the_list() {
        let mut q = Queue::default();
        q.select(Arc::new(vec![0, 1, 2]), 0);
        q.pending.push_back(9);
        for i in [9, 1, 2] {
            assert_eq!(q.step(false, false, Repeat::Off, false), Some(i));
        }
        for i in [1, 0] {
            assert_eq!(q.step(true, false, Repeat::Off, false), Some(i));
        }
        assert_eq!(q.step(true, false, Repeat::Off, false), None);
        assert!(q.trail.is_empty());
    }
}
