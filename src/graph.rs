//! Signal ↔ binding dependency graph, and who owns what.
//!
//! It knows nothing about values or the DOM: only ids, subscriptions, states and ownership. This makes it natively
//! testable, without a browser or wasm. It never calls back: `signals.rs` runs the JS code and asks here what is next.
//!
//! - **Ownership.** A node created while another one runs belongs to it. When the owner runs again or is disposed,
//!   everything it created goes first, so a replaced piece of UI stops listening.
//! - **One run per write.** Writing a signal only *marks*: direct readers become [`State::Dirty`], readers that depend on
//!   it through a memo become [`State::Check`]. Each one is then brought up to date once, whatever the number of paths.

use std::collections::VecDeque;

pub type SignalId = usize;
pub type BindingId = usize;

/// How much a binding knows about being out of date.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    #[default]
    Clean,
    /// A memo it reads may have changed: bring the memo up to date to know.
    Check,
    /// Something it reads did change.
    Dirty,
}

/// A binding at one point of its life. Ids are reused; `life` tells a binding from the next one with its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingRef {
    pub id: BindingId,
    life: u32,
}

/// Subscription of one run of a binding. Running again (or dying) changes `run`, which makes the old ones stale at once:
/// nobody has to search the subscriber lists to take them out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Subscription {
    id: BindingId,
    run: u32,
}

/// Lists that collect stale entries are cleaned when they reach this length, then at twice what was left.
const MIN_COMPACT: usize = 16;

#[derive(Default)]
struct Signal {
    subscribers: Vec<Subscription>,
    compact_at: usize,
    /// The memo that writes it, if any.
    memo: Option<BindingId>,
}

#[derive(Default)]
struct Binding {
    alive: bool,
    life: u32,
    run: u32,
    state: State,
    running: bool,
    /// Signal a memo writes.
    output: Option<SignalId>,
    /// Memo signals read in the last run (plain signals push their changes; only memos have to be asked).
    memos_read: Vec<SignalId>,
    /// Whether the last run read any signal at all.
    reads: bool,
    owner: Option<BindingId>,
    owned: Vec<BindingRef>,
    compact_at: usize,
}

#[derive(Default)]
pub struct DepGraph {
    signals: Vec<Signal>,
    free_signals: Vec<SignalId>,
    bindings: Vec<Binding>,
    free_bindings: Vec<BindingId>,
    /// Dead bindings whose id may still be on the call stack; `reap` makes them reusable.
    graveyard: Vec<BindingId>,
    /// Who registers the reads right now (`None` on top: nobody).
    tracking: Vec<Option<BindingId>>,
    /// Non-memo bindings waiting to be brought up to date.
    queue: VecDeque<BindingRef>,
}

impl DepGraph {
    // --- Signals ---------------------------------------------------------------------------------------------------

    pub fn add_signal(&mut self) -> SignalId {
        if let Some(id) = self.free_signals.pop() {
            return id;
        }
        self.signals.push(Signal::default());
        self.signals.len() - 1
    }

    /// Forgets a signal nobody can reach any more; its id will be reused.
    pub fn remove_signal(&mut self, signal: SignalId) {
        self.signals[signal] = Signal::default();
        self.free_signals.push(signal);
    }

    /// The memo behind a signal when its value may be out of date.
    pub fn stale_memo(&self, signal: SignalId) -> Option<BindingId> {
        let memo = self.signals.get(signal)?.memo?;
        let binding = &self.bindings[memo];
        (binding.alive && !binding.running && binding.state != State::Clean).then_some(memo)
    }

    // --- Bindings and ownership ------------------------------------------------------------------------------------

    /// Registers a binding that belongs to `owner`. `output`: the signal it writes, for a memo.
    pub fn add_binding(&mut self, owner: Option<BindingId>, output: Option<SignalId>) -> BindingRef {
        let id = self.free_bindings.pop().unwrap_or_else(|| {
            self.bindings.push(Binding::default());
            self.bindings.len() - 1
        });
        // a dead owner (it was replaced while it ran) still collects: `take_owned` empties it when that run ends
        let binding = &mut self.bindings[id];
        binding.alive = true;
        binding.state = State::Clean;
        binding.output = output;
        binding.owner = owner;
        let reference = BindingRef { id, life: binding.life };
        if let Some(signal) = output {
            self.signals[signal].memo = Some(id);
        }
        if let Some(owner) = owner {
            if self.bindings[owner].owned.len() >= self.bindings[owner].compact_at.max(MIN_COMPACT) {
                let mut owned = std::mem::take(&mut self.bindings[owner].owned);
                owned.retain(|&child| self.is_alive(child));
                self.bindings[owner].compact_at = owned.len() * 2;
                self.bindings[owner].owned = owned;
            }
            self.bindings[owner].owned.push(reference);
        }
        reference
    }

    pub fn is_alive(&self, binding: BindingRef) -> bool {
        self.bindings.get(binding.id).is_some_and(|b| b.alive && b.life == binding.life)
    }

    pub fn owns_any(&self, id: BindingId) -> bool {
        !self.bindings[id].owned.is_empty()
    }

    /// Whether the last run read any signal: a binding that did not will never run again.
    pub fn has_reads(&self, id: BindingId) -> bool {
        self.bindings[id].reads
    }

    /// Disposes everything `id` owns, recursively. Returns the ids, each one after what it owned.
    pub fn take_owned(&mut self, id: BindingId) -> Vec<BindingId> {
        let mut dead = Vec::new();
        let mut pending = std::mem::take(&mut self.bindings[id].owned);
        while let Some(child) = pending.pop() {
            if !self.is_alive(child) {
                continue;
            }
            self.kill(child.id);
            dead.push(child.id);
            pending.append(&mut self.bindings[child.id].owned);
        }
        // parents were reached before what they own
        dead.reverse();
        dead
    }

    /// Ends a binding (not what it owns: see [`take_owned`](Self::take_owned)).
    pub fn kill(&mut self, id: BindingId) {
        let binding = &mut self.bindings[id];
        binding.alive = false;
        binding.life = binding.life.wrapping_add(1);
        binding.run = binding.run.wrapping_add(1);
        binding.state = State::Clean;
        binding.memos_read.clear();
        if let Some(signal) = binding.output.take()
            && self.signals[signal].memo == Some(id)
        {
            self.signals[signal].memo = None;
        }
        self.graveyard.push(id);
    }

    /// Makes the ids of dead bindings reusable. Only safe with no binding on the call stack.
    pub fn reap(&mut self) {
        for id in std::mem::take(&mut self.graveyard) {
            let binding = &mut self.bindings[id];
            *binding = Binding { life: binding.life, run: binding.run, ..Binding::default() };
            self.free_bindings.push(id);
        }
    }

    // --- Tracking --------------------------------------------------------------------------------------------------

    /// Registers a signal read by the binding under evaluation, if any.
    pub fn track_read(&mut self, signal: SignalId) {
        let Some(&Some(id)) = self.tracking.last() else {
            return;
        };
        let (Some(source), Some(binding)) = (self.signals.get_mut(signal), self.bindings.get_mut(id)) else {
            return;
        };
        if !binding.alive {
            return;
        }
        let subscription = Subscription { id, run: binding.run };
        // Repeated reads are nearly always the latest subscription. One that is not (another binding read in between)
        // is stored twice, which is harmless: marking a binding again does nothing.
        if source.subscribers.last() == Some(&subscription) {
            return;
        }
        if source.subscribers.len() >= source.compact_at.max(MIN_COMPACT) {
            let bindings = &self.bindings;
            source.subscribers.retain(|s| bindings[s.id].run == s.run);
            source.compact_at = source.subscribers.len() * 2;
        }
        source.subscribers.push(subscription);
        let is_memo = source.memo.is_some();
        let binding = &mut self.bindings[id];
        binding.reads = true;
        if is_memo {
            binding.memos_read.push(signal);
        }
    }

    /// Starts a run: forgets what the previous one read (it may change) and registers reads from now on.
    pub fn begin_run(&mut self, id: BindingId) {
        let binding = &mut self.bindings[id];
        binding.run = binding.run.wrapping_add(1);
        binding.state = State::Clean;
        binding.running = true;
        binding.reads = false;
        binding.memos_read.clear();
        self.tracking.push(Some(id));
    }

    pub fn end_run(&mut self, id: BindingId) {
        self.tracking.pop();
        self.bindings[id].running = false;
    }

    /// Number of the current run: changes every time the binding runs again or dies.
    pub fn run(&self, id: BindingId) -> u32 {
        self.bindings[id].run
    }

    /// Opens a scope whose reads subscribe nobody.
    pub fn begin_untracked(&mut self) {
        self.tracking.push(None);
    }

    pub fn end_untracked(&mut self) {
        self.tracking.pop();
    }

    // --- Changes ---------------------------------------------------------------------------------------------------

    /// Marks everything that depends on a signal that changed and queues what has to run. Bindings that are running right
    /// now are not marked but reported in `reentrant`: they wrote to something they read.
    pub fn mark_changed(&mut self, signal: SignalId, reentrant: &mut Vec<BindingId>) {
        self.mark_subscribers(signal, State::Dirty, reentrant);
    }

    fn mark_subscribers(&mut self, signal: SignalId, state: State, reentrant: &mut Vec<BindingId>) {
        let Some(source) = self.signals.get_mut(signal) else {
            return;
        };
        let mut subscribers = std::mem::take(&mut source.subscribers);
        subscribers.retain(|s| self.bindings[s.id].run == s.run);
        for s in &subscribers {
            self.mark(s.id, state, reentrant);
        }
        let source = &mut self.signals[signal];
        source.compact_at = subscribers.len() * 2;
        source.subscribers = subscribers;
    }

    fn mark(&mut self, id: BindingId, state: State, reentrant: &mut Vec<BindingId>) {
        let binding = &mut self.bindings[id];
        if binding.running {
            if !reentrant.contains(&id) {
                reentrant.push(id);
            }
            return;
        }
        let before = binding.state;
        if before >= state {
            return;
        }
        binding.state = state;
        if before != State::Clean {
            return; // whatever depends on it is already marked
        }
        match binding.output {
            // a memo waits to be read: its readers ask for it
            Some(signal) => self.mark_subscribers(signal, State::Check, reentrant),
            None => self.queue.push_back(BindingRef { id, life: binding.life }),
        }
    }

    pub fn next_queued(&mut self) -> Option<BindingRef> {
        while let Some(next) = self.queue.pop_front() {
            if self.is_alive(next) && self.bindings[next.id].state != State::Clean {
                return Some(next);
            }
        }
        None
    }

    pub fn state(&self, id: BindingId) -> State {
        self.bindings[id].state
    }

    /// The memos whose answer decides whether a [`State::Check`] binding has to run.
    pub fn memos_read(&self, id: BindingId) -> Vec<SignalId> {
        self.bindings[id].memos_read.clone()
    }

    /// Its memos did not change: nothing to do.
    pub fn settle(&mut self, id: BindingId) {
        self.bindings[id].state = State::Clean;
    }

    /// Owners of `id` that are out of date, outermost first. They go before it: running them may replace it.
    pub fn stale_owners(&self, id: BindingId) -> Vec<BindingRef> {
        let mut stale = Vec::new();
        let mut owner = self.bindings[id].owner;
        while let Some(id) = owner {
            let binding = &self.bindings[id];
            if binding.alive && binding.state != State::Clean {
                stale.push(BindingRef { id, life: binding.life });
            }
            owner = binding.owner;
        }
        stale.reverse();
        stale
    }

    /// `[signals, bindings]` in use.
    #[cfg(any(test, feature = "perf-probe"))]
    pub fn counts(&self) -> [usize; 2] {
        [
            self.signals.len() - self.free_signals.len(),
            self.bindings.len() - self.free_bindings.len() - self.graveyard.len(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `id` reading `signals`.
    fn run(g: &mut DepGraph, id: BindingId, signals: &[SignalId]) {
        g.begin_run(id);
        for &signal in signals {
            g.track_read(signal);
        }
        g.end_run(id);
    }

    fn binding(g: &mut DepGraph, signals: &[SignalId]) -> BindingRef {
        let b = g.add_binding(None, None);
        run(g, b.id, signals);
        b
    }

    fn memo(g: &mut DepGraph, signals: &[SignalId]) -> (BindingRef, SignalId) {
        let output = g.add_signal();
        let b = g.add_binding(None, Some(output));
        run(g, b.id, signals);
        (b, output)
    }

    /// Ids queued by a change, in order.
    fn change(g: &mut DepGraph, signal: SignalId) -> Vec<BindingId> {
        g.mark_changed(signal, &mut Vec::new());
        let mut ids = Vec::new();
        while let Some(next) = g.next_queued() {
            ids.push(next.id);
            g.settle(next.id);
        }
        ids
    }

    #[test]
    fn signal_ids_are_reused_only_after_being_removed() {
        let mut g = DepGraph::default();
        let (a, b) = (g.add_signal(), g.add_signal());
        assert_ne!(a, b);
        g.remove_signal(a);
        assert_eq!(g.add_signal(), a);
    }

    #[test]
    fn reads_outside_a_run_subscribe_nobody() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        g.track_read(s);
        assert!(change(&mut g, s).is_empty());
    }

    #[test]
    fn a_change_queues_every_reader_once_and_in_order() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let ids: Vec<_> = (0..40).map(|_| binding(&mut g, &[s, s]).id).collect();
        assert_eq!(change(&mut g, s), ids);
    }

    #[test]
    fn interleaved_repeated_reads_still_queue_once() {
        let mut g = DepGraph::default();
        let (s, other) = (g.add_signal(), g.add_signal());
        let outer = g.add_binding(None, None);
        g.begin_run(outer.id);
        g.track_read(s);
        let inner = binding(&mut g, &[s, other]);
        g.track_read(s);
        g.end_run(outer.id);
        assert_eq!(change(&mut g, s), [outer.id, inner.id]);
    }

    #[test]
    fn a_new_run_forgets_the_signals_it_no_longer_reads() {
        let mut g = DepGraph::default();
        let (a, b) = (g.add_signal(), g.add_signal());
        let id = binding(&mut g, &[a]).id;
        run(&mut g, id, &[b]);
        assert!(change(&mut g, a).is_empty());
        assert_eq!(change(&mut g, b), [id]);
    }

    #[test]
    fn untracked_reads_do_not_subscribe_and_the_scope_ends() {
        let mut g = DepGraph::default();
        let (a, b) = (g.add_signal(), g.add_signal());
        let id = g.add_binding(None, None).id;
        g.begin_run(id);
        g.begin_untracked();
        g.track_read(a);
        g.end_untracked();
        g.track_read(b);
        g.end_run(id);
        assert!(change(&mut g, a).is_empty());
        assert_eq!(change(&mut g, b), [id]);
    }

    #[test]
    fn readers_of_a_memo_are_asked_to_check_and_direct_readers_are_dirty() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let (m, output) = memo(&mut g, &[s]);
        let (through, both) = (binding(&mut g, &[output]), binding(&mut g, &[output, s]));
        g.mark_changed(s, &mut Vec::new());
        assert_eq!(g.state(m.id), State::Dirty);
        assert_eq!(g.state(through.id), State::Check);
        assert_eq!(g.state(both.id), State::Dirty);
        assert_eq!(g.stale_memo(output), Some(m.id));
        assert_eq!(g.memos_read(through.id), [output]);
        // four paths or one, each reader is queued once
        assert_eq!(g.next_queued().map(|b| b.id), Some(through.id));
        assert_eq!(g.next_queued().map(|b| b.id), Some(both.id));
        assert!(g.next_queued().is_none());
    }

    #[test]
    fn a_running_binding_is_reported_instead_of_marked() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let id = g.add_binding(None, None).id;
        g.begin_run(id);
        g.track_read(s);
        let mut reentrant = Vec::new();
        g.mark_changed(s, &mut reentrant);
        assert_eq!(reentrant, [id]);
        assert_eq!(g.state(id), State::Clean);
        assert!(g.next_queued().is_none());
    }

    #[test]
    fn taking_what_a_binding_owns_silences_it_and_lists_the_innermost_first() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let parent = g.add_binding(None, None);
        let child = g.add_binding(Some(parent.id), None);
        let grandchild = g.add_binding(Some(child.id), None);
        for b in [parent, child, grandchild] {
            run(&mut g, b.id, &[s]);
        }
        assert_eq!(g.take_owned(parent.id), [grandchild.id, child.id]);
        assert!(g.is_alive(parent) && !g.is_alive(child) && !g.is_alive(grandchild));
        assert_eq!(change(&mut g, s), [parent.id]);
    }

    #[test]
    fn a_reused_id_is_not_taken_for_the_binding_that_had_it() {
        let mut g = DepGraph::default();
        let (s, other) = (g.add_signal(), g.add_signal());
        let old = binding(&mut g, &[s]);
        g.mark_changed(s, &mut Vec::new()); // queued, and it dies before its turn
        g.kill(old.id);
        assert_ne!(g.add_binding(None, None).id, old.id, "the id may still be on the stack");
        g.reap();
        let new = binding(&mut g, &[other]);
        assert_eq!(new.id, old.id);
        assert!(!g.is_alive(old) && g.is_alive(new));
        assert!(g.next_queued().is_none());
        assert!(change(&mut g, s).is_empty());
        assert_eq!(change(&mut g, other), [new.id]);
    }

    #[test]
    fn stale_owners_come_outermost_first() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let a = binding(&mut g, &[s]);
        let b = g.add_binding(Some(a.id), None);
        let c = g.add_binding(Some(b.id), None);
        run(&mut g, b.id, &[s]);
        run(&mut g, c.id, &[s]);
        g.mark_changed(s, &mut Vec::new());
        assert_eq!(g.stale_owners(c.id), [a, b]);
    }

    #[test]
    fn lists_do_not_grow_with_what_died() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let owner = g.add_binding(None, None);
        for _ in 0..1000 {
            let child = g.add_binding(Some(owner.id), None);
            run(&mut g, child.id, &[s]);
            g.kill(child.id);
            g.reap();
        }
        assert!(g.signals[s].subscribers.len() <= MIN_COMPACT);
        assert!(g.bindings[owner.id].owned.len() <= MIN_COMPACT);
        assert_eq!(g.counts(), [1, 1]);
        assert_eq!(g.bindings.len(), 2, "one id, used a thousand times");
    }
}
