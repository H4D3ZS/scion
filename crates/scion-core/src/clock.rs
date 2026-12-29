//! Seekable deterministic virtual clock for timers, debouncers, and animations.

use std::collections::HashMap;

use crate::id::TimerId;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScheduledTimer {
    id: TimerId,
    deadline_ms: u64,
    interval_ms: Option<u64>,
    debounce_key: Option<String>,
    /// Fires once per clock advance (one per presented frame), never catching up.
    per_frame: bool,
}

/// Deterministic virtual clock used by all framework timers, debouncers, and transition clocks.
///
/// In production, the platform event loop advances the clock via monotonic system ticks.
/// Under `scion mcp` and `scion verify`, [`VirtualClock::advance_clock`] fast-forwards time
/// deterministically in 0ms of wall-clock time so tests and AI agents never rely on `sleep()`.
#[derive(Clone, Debug, Default)]
pub struct VirtualClock {
    now_ms: u64,
    next_timer_id: u64,
    timers: Vec<ScheduledTimer>,
    debounce_keys: HashMap<String, TimerId>,
}

impl VirtualClock {
    /// Creates a new virtual clock starting at `0ms`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new virtual clock starting at a specific timestamp in milliseconds.
    pub fn with_initial_ms(initial_ms: u64) -> Self {
        Self {
            now_ms: initial_ms,
            ..Self::default()
        }
    }

    /// Returns the current virtual timestamp in milliseconds.
    #[inline]
    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// Returns the number of currently active (pending) timers.
    #[inline]
    pub fn pending_count(&self) -> usize {
        self.timers.len()
    }

    /// Returns the earliest pending timer deadline in milliseconds, if any.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.timers.iter().map(|t| t.deadline_ms).min()
    }

    /// Schedules a one-shot timer to fire after `delay_ms` milliseconds from [`Self::now_ms`].
    pub fn schedule_after(&mut self, delay_ms: u64) -> TimerId {
        let id = self.alloc_id();
        self.timers.push(ScheduledTimer {
            id,
            deadline_ms: self.now_ms.saturating_add(delay_ms),
            interval_ms: None,
            debounce_key: None,
            per_frame: false,
        });
        id
    }

    /// Schedules a repeating timer that fires every `interval_ms` milliseconds.
    ///
    /// An `interval_ms` of `0` is clamped to `1` millisecond to guarantee forward progress.
    pub fn schedule_interval(&mut self, interval_ms: u64) -> TimerId {
        let interval = interval_ms.max(1);
        let id = self.alloc_id();
        self.timers.push(ScheduledTimer {
            id,
            deadline_ms: self.now_ms.saturating_add(interval),
            interval_ms: Some(interval),
            debounce_key: None,
            per_frame: false,
        });
        id
    }

    /// Schedules (or resets) a debounced one-shot timer associated with `key`.
    ///
    /// Any previously pending timer for the same `key` is cancelled before scheduling the new one.
    pub fn schedule_debounce(&mut self, key: impl Into<String>, delay_ms: u64) -> TimerId {
        let key = key.into();
        if let Some(prev) = self.debounce_keys.remove(&key) {
            self.cancel_timer(prev);
        }
        let id = self.alloc_id();
        self.debounce_keys.insert(key.clone(), id);
        self.timers.push(ScheduledTimer {
            id,
            deadline_ms: self.now_ms.saturating_add(delay_ms),
            interval_ms: None,
            debounce_key: Some(key),
            per_frame: false,
        });
        id
    }

    /// Schedules a per-frame timer: it fires exactly once in every [`Self::advance_clock`] (each
    /// presented frame), however long the frame was, so a driver runs once per vsync at 60Hz or
    /// 240Hz alike instead of catching up like an interval.
    pub fn schedule_frame(&mut self) -> TimerId {
        let id = self.alloc_id();
        self.timers.push(ScheduledTimer {
            id,
            deadline_ms: self.now_ms.saturating_add(1),
            interval_ms: Some(1),
            debounce_key: None,
            per_frame: true,
        });
        id
    }

    /// Cancels a pending timer. Returns `true` if the timer existed and was removed.
    pub fn cancel_timer(&mut self, id: TimerId) -> bool {
        if let Some(pos) = self.timers.iter().position(|t| t.id == id) {
            let removed = self.timers.swap_remove(pos);
            if let Some(key) = removed.debounce_key
                && self.debounce_keys.get(&key) == Some(&id) {
                    self.debounce_keys.remove(&key);
                }
            true
        } else {
            false
        }
    }

    /// Advances the virtual clock by `ms` milliseconds and returns all [`TimerId`]s that fired,
    /// in deterministic chronological order (breaking ties by ascending [`TimerId`]).
    ///
    /// Repeating interval timers fire once for every completed interval within `(old_now, new_now]`
    /// and remain scheduled for their next deadline.
    pub fn advance_clock(&mut self, ms: u64) -> Vec<TimerId> {
        let target_ms = self.now_ms.saturating_add(ms);
        let mut fired = Vec::new();

        loop {
            // Find the earliest due timer at or before `target_ms`.
            let next_idx = self
                .timers
                .iter()
                .enumerate()
                .filter(|(_, t)| t.deadline_ms <= target_ms)
                .min_by_key(|(_, t)| (t.deadline_ms, t.id))
                .map(|(idx, _)| idx);

            let Some(idx) = next_idx else {
                break;
            };

            let due_at = self.timers[idx].deadline_ms;
            self.now_ms = due_at;
            let timer_id = self.timers[idx].id;
            fired.push(timer_id);

            if self.timers[idx].per_frame {
                self.timers[idx].deadline_ms = target_ms.saturating_add(1);
            } else if let Some(interval) = self.timers[idx].interval_ms {
                self.timers[idx].deadline_ms = due_at.saturating_add(interval);
            } else {
                let removed = self.timers.swap_remove(idx);
                if let Some(key) = removed.debounce_key
                    && self.debounce_keys.get(&key) == Some(&timer_id) {
                        self.debounce_keys.remove(&key);
                    }
            }
        }

        self.now_ms = target_ms;
        fired
    }

    /// Pops the next single timer due at or before `target_ms`, advancing `now_ms` to its
    /// deadline. Returns `Some((timer_id, is_repeating))` or `None` if no timer is due.
    pub(crate) fn pop_next_due(&mut self, target_ms: u64) -> Option<(TimerId, bool)> {
        let idx = self
            .timers
            .iter()
            .enumerate()
            .filter(|(_, t)| t.deadline_ms <= target_ms)
            .min_by_key(|(_, t)| (t.deadline_ms, t.id))
            .map(|(idx, _)| idx)?;

        let due_at = self.timers[idx].deadline_ms;
        self.now_ms = due_at;
        let timer_id = self.timers[idx].id;

        if self.timers[idx].per_frame {
            self.timers[idx].deadline_ms = target_ms.saturating_add(1);
            Some((timer_id, true))
        } else if let Some(interval) = self.timers[idx].interval_ms {
            self.timers[idx].deadline_ms = due_at.saturating_add(interval);
            Some((timer_id, true))
        } else {
            let removed = self.timers.swap_remove(idx);
            if let Some(key) = removed.debounce_key
                && self.debounce_keys.get(&key) == Some(&timer_id) {
                    self.debounce_keys.remove(&key);
                }
            Some((timer_id, false))
        }
    }

    /// The timers that fire more than once.
    pub(crate) fn repeating(&self) -> Vec<TimerId> {
        self.timers.iter().filter(|timer| timer.interval_ms.is_some()).map(|timer| timer.id).collect()
    }

    /// Returns `true` if `id` is currently scheduled on this clock.
    #[inline]
    pub(crate) fn has_timer(&self, id: TimerId) -> bool {
        self.timers.iter().any(|t| t.id == id)
    }

    /// Advances `now_ms` directly to `target_ms` (never moving backwards).
    #[inline]
    pub(crate) fn set_now_ms(&mut self, target_ms: u64) {
        if target_ms > self.now_ms {
            self.now_ms = target_ms;
        }
    }

    fn alloc_id(&mut self) -> TimerId {
        self.next_timer_id += 1;
        TimerId(self.next_timer_id)
    }
}
