use std::{cell::RefCell, cmp::Ordering, collections::HashMap, mem};

use super::{Candidate, Phase};

type RoutePair = (usize, usize);

const RETAIN_CANDIDATES: usize = 4_096;
const DENSE_INDEX_BYTES: usize = 2 * 1024 * 1024;
const INSERTION_SORT_LIMIT: usize = 8;

#[derive(Clone, Copy, Default)]
pub(super) struct Options {
    reuse: bool,
    slots: bool,
    dense: bool,
    incremental: bool,
    lazy: bool,
    short_sort: bool,
}

impl Options {
    pub(super) fn repair() -> Self {
        use crate::repair_flags::enabled;

        let dense = enabled(9);
        let incremental = enabled(10);
        let lazy = enabled(11);
        Self {
            reuse: enabled(7),
            slots: enabled(8) || dense || incremental || lazy,
            dense,
            incremental,
            lazy,
            short_sort: enabled(12),
        }
    }
}

#[derive(Default)]
struct Legacy {
    candidates: HashMap<RoutePair, Candidate>,
    order: Vec<RoutePair>,
}

enum Storage {
    Legacy(Legacy),
    Slots(Slots),
}

impl Default for Storage {
    fn default() -> Self {
        Self::Legacy(Legacy::default())
    }
}

#[derive(Default)]
struct Scratch {
    legacy: Option<Legacy>,
    slots: Option<Slots>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = const { RefCell::new(Scratch { legacy: None, slots: None }) };
}

/// Owns a repair's candidate storage until all search and stop callbacks have returned.
/// Taking the buffer out of TLS leaves the worker free to reenter repair from a callback.
#[derive(Default)]
pub(super) struct Candidates {
    storage: Storage,
    options: Options,
}

impl Candidates {
    pub(super) fn configure(&mut self, options: Options) {
        self.options = options;
        if options.slots {
            let mut slots = options
                .reuse
                .then(|| SCRATCH.with_borrow_mut(|item| item.slots.take()))
                .flatten()
                .unwrap_or_default();
            slots.index.use_dense = options.dense;
            self.storage = Storage::Slots(slots);
        } else if options.reuse {
            let legacy = SCRATCH
                .with_borrow_mut(|item| item.legacy.take())
                .unwrap_or_default();
            self.storage = Storage::Legacy(legacy);
        }
    }

    pub(super) fn ensure_routes(&mut self, routes: usize) {
        if let Storage::Slots(slots) = &mut self.storage {
            slots.ensure_routes(routes);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        let empty = match &self.storage {
            Storage::Legacy(legacy) => legacy.order.is_empty(),
            Storage::Slots(slots) => slots.order.is_empty(),
        };
        #[cfg(feature = "repair-profile")]
        if empty {
            note_live(0);
        }
        empty
    }

    pub(super) fn record(&mut self, candidate: Candidate, phase: Phase, epsilon: f64) {
        let pair = candidate.pair();
        match &mut self.storage {
            Storage::Legacy(legacy) => {
                let previous = legacy.candidates.get(&pair).copied();
                if replaces(candidate.evaluation, previous, phase, epsilon) {
                    note_write(previous.is_some());
                    if previous.is_none() {
                        legacy.order.push(pair);
                    }
                    legacy.candidates.insert(pair, candidate);
                }
            }
            Storage::Slots(slots) => {
                let slot = slots.find(pair, self.options.lazy);
                let previous = slot.map(|slot| slots.candidates[slot].candidate);
                if replaces(candidate.evaluation, previous, phase, epsilon) {
                    note_write(previous.is_some());
                    slots.record(pair, slot, candidate, self.options.incremental);
                }
            }
        }
    }

    pub(super) fn rank_best(&mut self, stop: &mut dyn FnMut() -> bool) -> Option<Candidate> {
        match &mut self.storage {
            Storage::Legacy(legacy) => {
                note_live(legacy.order.len());
                let compare = |left: &RoutePair, right: &RoutePair| {
                    compare(legacy.candidates[left], legacy.candidates[right])
                };
                stable_sort(&mut legacy.order, self.options.short_sort, compare);
                let first = legacy.candidates[&legacy.order[0]];
                #[cfg(feature = "repair-profile")]
                if let Some(pair) = legacy.order.get(1) {
                    crate::repair_profile::near_tie(
                        first.evaluation,
                        legacy.candidates[pair].evaluation,
                    );
                }
                Some(first)
            }
            Storage::Slots(slots) => {
                note_live(slots.order.len());
                if !slots.rank(self.options.incremental, self.options.short_sort, stop) {
                    return None;
                }
                let first = slots.candidates[slots.order[0]].candidate;
                #[cfg(feature = "repair-profile")]
                if let Some(&slot) = slots.order.get(1) {
                    crate::repair_profile::near_tie(
                        first.evaluation,
                        slots.candidates[slot].candidate.evaluation,
                    );
                }
                Some(first)
            }
        }
    }

    pub(super) fn invalidate(
        &mut self,
        route_a: usize,
        route_b: usize,
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        let touches =
            |candidate: Candidate| candidate.touches(route_a) || candidate.touches(route_b);
        match &mut self.storage {
            Storage::Legacy(legacy) => {
                legacy.order.retain(|pair| {
                    if touches(legacy.candidates[pair]) {
                        crate::repair_count!(invalidations);
                        legacy.candidates.remove(pair);
                        false
                    } else {
                        true
                    }
                });
                true
            }
            Storage::Slots(slots) => slots.invalidate(touches, self.options.lazy, stop),
        }
    }
}

impl Drop for Candidates {
    fn drop(&mut self) {
        if !self.options.reuse {
            return;
        }
        match mem::take(&mut self.storage) {
            Storage::Legacy(mut legacy) => {
                if legacy.candidates.capacity() <= RETAIN_CANDIDATES
                    && legacy.order.capacity() <= RETAIN_CANDIDATES
                {
                    legacy.candidates.clear();
                    legacy.order.clear();
                    let _ = SCRATCH.try_with(|scratch| scratch.borrow_mut().legacy = Some(legacy));
                }
            }
            Storage::Slots(mut slots) => {
                if slots.can_retain() {
                    slots.clear();
                    let _ = SCRATCH.try_with(|scratch| scratch.borrow_mut().slots = Some(slots));
                }
            }
        }
    }
}

fn replaces(evaluation: f64, previous: Option<Candidate>, phase: Phase, epsilon: f64) -> bool {
    let previous = previous.map_or(f64::from(i32::MAX), |candidate| candidate.evaluation);
    match phase {
        Phase::Local => evaluation - previous < -epsilon && evaluation < -epsilon,
        Phase::Repair => evaluation < previous,
    }
}

fn compare(left: Candidate, right: Candidate) -> Ordering {
    crate::repair_count!(sort_comparisons);
    left.evaluation
        .partial_cmp(&right.evaluation)
        .expect("candidate evaluation is finite")
        .then_with(|| right.gain.cmp(&left.gain))
}

fn stable_sort<T>(items: &mut [T], short: bool, compare: impl FnMut(&T, &T) -> Ordering) {
    if !short || items.len() > INSERTION_SORT_LIMIT {
        items.sort_by(compare);
        return;
    }
    let mut compare = compare;
    for index in 1..items.len() {
        let mut current = index;
        while current > 0 && compare(&items[current], &items[current - 1]).is_lt() {
            items.swap(current, current - 1);
            current -= 1;
        }
    }
}

fn note_write(replacement: bool) {
    if replacement {
        crate::repair_count!(pair_replacements);
    } else {
        crate::repair_count!(pair_inserts);
    }
}

fn note_live(_size: usize) {
    #[cfg(feature = "repair-profile")]
    crate::repair_profile::live_pairs(_size);
}

#[derive(Clone, Copy, Default)]
struct DenseEntry {
    epoch: u32,
    slot: u32,
}

struct DenseIndex {
    epoch: u32,
    entries: Vec<DenseEntry>,
}

impl Default for DenseIndex {
    fn default() -> Self {
        Self {
            epoch: 1,
            entries: Vec::new(),
        }
    }
}

impl DenseIndex {
    fn ensure_routes(&mut self, routes: usize) -> bool {
        let max_entries = DENSE_INDEX_BYTES / mem::size_of::<DenseEntry>();
        let Some(entries) = routes
            .checked_mul(routes.saturating_sub(1))
            .map(|pairs| pairs / 2)
            .filter(|&entries| entries <= max_entries)
        else {
            return false;
        };
        if entries > self.entries.capacity() {
            let capacity = entries.max(self.entries.capacity() * 2).min(max_entries);
            self.entries.reserve_exact(capacity - self.entries.len());
        }
        if entries > self.entries.len() {
            self.entries.resize(entries, DenseEntry::default());
        }
        true
    }

    /// The route count has already passed the checked size and memory bounds.
    fn offset((left, right): RoutePair) -> usize {
        right * (right - 1) / 2 + left
    }

    fn get(&self, pair: RoutePair) -> Option<usize> {
        let entry = self.entries[Self::offset(pair)];
        (entry.epoch == self.epoch).then_some(entry.slot as usize)
    }

    fn insert(&mut self, pair: RoutePair, slot: usize) {
        self.entries[Self::offset(pair)] = DenseEntry {
            epoch: self.epoch,
            slot: slot as u32,
        };
    }

    fn remove(&mut self, pair: RoutePair) {
        self.entries[Self::offset(pair)].epoch = 0;
    }

    fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.entries.fill(DenseEntry::default());
            self.epoch = 1;
        }
    }
}

#[derive(Default)]
struct PairIndex {
    use_dense: bool,
    dense: DenseIndex,
    sparse: HashMap<RoutePair, usize>,
}

impl PairIndex {
    fn get(&self, pair: RoutePair) -> Option<usize> {
        if self.use_dense {
            self.dense.get(pair)
        } else {
            self.sparse.get(&pair).copied()
        }
    }

    fn insert(&mut self, pair: RoutePair, slot: usize) {
        if self.use_dense {
            self.dense.insert(pair, slot);
        } else {
            self.sparse.insert(pair, slot);
        }
    }

    fn remove(&mut self, pair: RoutePair) {
        if self.use_dense {
            self.dense.remove(pair);
        } else {
            self.sparse.remove(&pair);
        }
    }
}

#[derive(Clone, Copy)]
struct Slot {
    candidate: Candidate,
    live: bool,
    changed: bool,
}

#[derive(Clone, Copy)]
struct RankedSlot {
    slot: usize,
    prior: usize,
}

#[derive(Default)]
struct Slots {
    index: PairIndex,
    candidates: Vec<Slot>,
    order: Vec<usize>,
    free: Vec<usize>,
    changed: Vec<RankedSlot>,
    survivors: Vec<RankedSlot>,
    changed_count: usize,
    ranked: bool,
}

impl Slots {
    fn ensure_routes(&mut self, routes: usize) {
        if self.index.use_dense && !self.index.dense.ensure_routes(routes) {
            self.index.use_dense = false;
            for &slot in &self.order {
                self.index
                    .insert(self.candidates[slot].candidate.pair(), slot);
            }
        }
    }

    fn find(&self, pair: RoutePair, lazy: bool) -> Option<usize> {
        self.index.get(pair).filter(|&slot| {
            !lazy || {
                let entry = &self.candidates[slot];
                entry.live && entry.candidate.pair() == pair
            }
        })
    }

    fn record(
        &mut self,
        pair: RoutePair,
        slot: Option<usize>,
        candidate: Candidate,
        incremental: bool,
    ) {
        if let Some(slot) = slot {
            let entry = &mut self.candidates[slot];
            entry.candidate = candidate;
            self.changed_count += usize::from(incremental && !entry.changed);
            entry.changed = incremental;
            return;
        }
        let entry = Slot {
            candidate,
            live: true,
            changed: incremental,
        };
        let index = if let Some(free) = self.free.pop() {
            self.candidates[free] = entry;
            free
        } else {
            let index = self.candidates.len();
            self.candidates.push(entry);
            index
        };
        self.index.insert(pair, index);
        self.order.push(index);
        self.changed_count += usize::from(incremental);
    }

    fn rank(
        &mut self,
        incremental: bool,
        short_sort: bool,
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        if incremental && self.ranked && self.changed_count == 0 {
            return true;
        }
        if incremental && self.ranked && self.changed_count <= self.order.len() / 2 {
            if !self.merge_changed(short_sort, stop) {
                return false;
            }
        } else {
            let candidates = &self.candidates;
            stable_sort(&mut self.order, short_sort, |&left, &right| {
                compare(candidates[left].candidate, candidates[right].candidate)
            });
            if incremental {
                for &slot in &self.order {
                    self.candidates[slot].changed = false;
                }
            }
        }
        self.changed_count = 0;
        self.ranked = true;
        true
    }

    fn merge_changed(&mut self, short_sort: bool, stop: &mut dyn FnMut() -> bool) -> bool {
        self.changed.clear();
        self.survivors.clear();
        for (prior, &slot) in self.order.iter().enumerate() {
            if prior != 0 && prior % 256 == 0 && stop() {
                return false;
            }
            let item = RankedSlot { slot, prior };
            if self.candidates[slot].changed {
                self.candidates[slot].changed = false;
                self.changed.push(item);
            } else {
                self.survivors.push(item);
            }
        }

        // Both lists preserve the prior order on equal keys. The prior ordinal
        // recovers order across the two lists even for an updated existing pair.
        let candidates = &self.candidates;
        let compare_ranked = |left: &RankedSlot, right: &RankedSlot| {
            compare(
                candidates[left.slot].candidate,
                candidates[right.slot].candidate,
            )
            .then_with(|| left.prior.cmp(&right.prior))
        };
        stable_sort(&mut self.changed, short_sort, compare_ranked);
        let mut changed = self.changed.iter().peekable();
        let mut survivors = self.survivors.iter().peekable();
        for (position, destination) in self.order.iter_mut().enumerate() {
            if position != 0 && position % 256 == 0 && stop() {
                return false;
            }
            *destination = match (changed.peek(), survivors.peek()) {
                (Some(left), Some(right)) if compare_ranked(left, right).is_gt() => {
                    survivors.next().unwrap().slot
                }
                (Some(_), _) => changed.next().unwrap().slot,
                (None, _) => survivors.next().unwrap().slot,
            };
        }
        true
    }

    fn invalidate(
        &mut self,
        touches: impl Fn(Candidate) -> bool,
        lazy: bool,
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        self.order.retain(|&slot| {
            let entry = &mut self.candidates[slot];
            if touches(entry.candidate) {
                crate::repair_count!(invalidations);
                entry.live = false;
                self.changed_count -= usize::from(entry.changed);
                self.free.push(slot);
                if !lazy {
                    self.index.remove(entry.candidate.pair());
                }
                false
            } else {
                true
            }
        });
        if lazy
            && !self.index.use_dense
            && self.index.sparse.len() > 4 * self.candidates.len().max(64)
        {
            self.index.sparse.clear();
            for (position, &slot) in self.order.iter().enumerate() {
                if position != 0 && position % 256 == 0 && stop() {
                    return false;
                }
                self.index
                    .insert(self.candidates[slot].candidate.pair(), slot);
            }
        }
        true
    }

    fn can_retain(&self) -> bool {
        [
            self.index.sparse.capacity(),
            self.candidates.capacity(),
            self.order.capacity(),
            self.free.capacity(),
            self.changed.capacity(),
            self.survivors.capacity(),
        ]
        .into_iter()
        .all(|capacity| capacity <= RETAIN_CANDIDATES)
    }

    fn clear(&mut self) {
        self.index.sparse.clear();
        self.index.dense.clear();
        self.candidates.clear();
        self.order.clear();
        self.free.clear();
        self.changed.clear();
        self.survivors.clear();
        self.changed_count = 0;
        self.ranked = false;
    }
}

#[cfg(all(test, feature = "repair-experiments"))]
mod tests;
