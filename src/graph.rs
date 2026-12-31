//! Signal ↔ binding dependency graph.
//!
//! It knows nothing about values or the DOM: only ids and subscriptions. This
//! makes it natively testable, without a browser or wasm.

pub type SignalId = usize;
pub type BindingId = usize;

/// Sentinel binding for untracked scopes: it does not exist in `dependencies`,
/// so every read made under it is discarded without subscribing.
pub const UNTRACKED: BindingId = BindingId::MAX;

#[cfg(feature = "perf-snapshot")]
#[derive(Default)]
pub(crate) struct SubscriberSnapshot {
    inline: [BindingId; 8],
    len: usize,
    overflow: Vec<BindingId>,
}
#[cfg(feature = "perf-snapshot")]
impl IntoIterator for SubscriberSnapshot {
    type Item = BindingId;
    type IntoIter = std::iter::Chain<
        std::iter::Take<std::array::IntoIter<BindingId, 8>>,
        std::vec::IntoIter<BindingId>,
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.inline.into_iter().take(self.len).chain(self.overflow)
    }
}


#[derive(Default)]
pub struct DepGraph {
    /// Per signal: subscribed bindings.
    subscribers: Vec<Vec<BindingId>>,
    /// Per binding: signals it read during its last evaluation.
    dependencies: std::collections::HashMap<BindingId, Vec<SignalId>>,
    #[cfg(feature = "perf-deps")]
    seen: std::collections::HashMap<BindingId, std::collections::HashSet<SignalId>>,
    /// Stack of bindings under evaluation (the top one registers reads).
    tracking: Vec<BindingId>,
    /// IDs are never reused. A notification snapshot may outlive disposal, and
    /// reusing an ID there could run an unrelated new binding.
    next_binding: BindingId,
}

impl DepGraph {
    pub fn add_signal(&mut self) -> SignalId {
        self.subscribers.push(Vec::new());
        self.subscribers.len() - 1
    }

    pub fn add_binding(&mut self) -> BindingId {
        let binding = self.next_binding;
        self.next_binding += 1;
        self.dependencies.insert(binding, Vec::new());
        #[cfg(feature = "perf-deps")]
        self.seen.insert(binding, std::collections::HashSet::new());
        binding
    }

    /// Registers a signal read by the binding under evaluation, if any.
    pub fn track_read(&mut self, signal: SignalId) {
        let Some(&binding) = self.tracking.last() else {
            return;
        };
        let Some(deps) = self.dependencies.get_mut(&binding) else {
            return;
        };
        // Consecutive duplicate reads are common; skip the linear scan.
        if deps.last() == Some(&signal) {
            return;
        }
        #[cfg(feature = "perf-deps")]
        let duplicate = {
            let seen = self.seen.get_mut(&binding).expect("active binding has dependency tracking state");
            if seen.capacity() > 0 { !seen.insert(signal) }
            else if deps.len() >= 32 { seen.extend(deps.iter().copied()); !seen.insert(signal) }
            else { deps.contains(&signal) }
        };
        #[cfg(not(feature = "perf-deps"))]
        let duplicate = deps.contains(&signal);
        if !duplicate {
            deps.push(signal);
            if let Some(subs) = self.subscribers.get_mut(signal) {
                subs.push(binding);
            }
        }
    }

    /// Opens a binding's tracking scope, discarding its dependencies from the
    /// previous evaluation (they may have changed).
    pub fn begin_tracking(&mut self, binding: BindingId) {
        #[cfg(feature = "perf-deps")]
        if let Some(seen) = self.seen.get_mut(&binding) {
            seen.clear();
        }
        if let Some(deps) = self.dependencies.get_mut(&binding) {
            #[cfg(feature = "perf-deps")]
            for signal in deps.drain(..) {
                if let Some(subs) = self.subscribers.get_mut(signal) { subs.retain(|&b| b != binding); }
            }
            #[cfg(not(feature = "perf-deps"))]
            for signal in std::mem::take(deps) {
                if let Some(subs) = self.subscribers.get_mut(signal) { subs.retain(|&b| b != binding); }
            }
        }
        self.tracking.push(binding);
    }

    pub fn end_tracking(&mut self) {
        self.tracking.pop();
    }

    /// Removes all subscriptions and per-binding dependency allocations.
    /// Existing snapshots can still contain this ID, which stays unique and
    /// therefore becomes a harmless no-op at dispatch time.
    pub fn dispose_binding(&mut self, binding: BindingId) {
        let Some(deps) = self.dependencies.remove(&binding) else {
            return;
        };
        #[cfg(feature = "perf-deps")]
        self.seen.remove(&binding);
        for signal in deps {
            if let Some(subscribers) = self.subscribers.get_mut(signal) {
                subscribers.retain(|&subscriber| subscriber != binding);
                if subscribers.capacity() > 16 && subscribers.len() < subscribers.capacity() / 2 {
                    subscribers.shrink_to_fit();
                }
            }
        }
    }

    /// Whether `binding` is anywhere on the tracking stack right now, i.e.
    /// its expression is currently mid-evaluation (possibly nested inside
    /// another binding's evaluation via a reentrant signal write).
    pub fn is_evaluating(&self, binding: BindingId) -> bool {
        self.tracking.contains(&binding)
    }

    /// Snapshot of bindings to notify after a signal write (cloned so notification
    /// can run bindings without holding the runtime borrow).
    #[cfg(not(feature = "perf-snapshot"))]
    pub(crate) fn subscriber_snapshot(&self, signal: SignalId) -> Vec<BindingId> {
        self.subscribers.get(signal).cloned().unwrap_or_default()
    }
    #[cfg(feature = "perf-snapshot")]
    pub(crate) fn subscriber_snapshot(&self, signal: SignalId) -> SubscriberSnapshot {
        let subs = self.subscribers.get(signal).map(Vec::as_slice).unwrap_or_default();
        let mut out = SubscriberSnapshot::default();
        if subs.len() <= out.inline.len() {
            out.inline[..subs.len()].copy_from_slice(subs);
            out.len = subs.len();
        } else {
            out.overflow = subs.to_vec();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscriber_snapshot_preserves_order_and_survives_graph_changes() {
        for count in [0, 1, 7, 8, 9, 256] {
            let mut graph = DepGraph::default();
            let signal = graph.add_signal();
            for _ in 0..count {
                let binding = graph.add_binding();
                graph.begin_tracking(binding);
                graph.track_read(signal);
                graph.end_tracking();
            }
            let snapshot = graph.subscriber_snapshot(signal);
            for binding in 0..count {
                graph.begin_tracking(binding);
                graph.end_tracking();
            }
            assert_eq!(snapshot.into_iter().collect::<Vec<_>>(), (0..count).collect::<Vec<_>>());
            assert!(graph.subscriber_snapshot(signal).into_iter().next().is_none());
        }
    }

    #[test]
    fn disposing_binding_removes_its_dependencies_and_keeps_ids_unique() {
        let mut graph = DepGraph::default();
        let signal = graph.add_signal();
        let removed = graph.add_binding();
        graph.begin_tracking(removed);
        graph.track_read(signal);
        graph.end_tracking();
        assert_eq!(
            graph
                .subscriber_snapshot(signal)
                .into_iter()
                .collect::<Vec<_>>(),
            vec![removed]
        );

        graph.dispose_binding(removed);
        assert!(
            graph
                .subscriber_snapshot(signal)
                .into_iter()
                .next()
                .is_none()
        );
        assert!(!graph.dependencies.contains_key(&removed));

        let replacement = graph.add_binding();
        assert_ne!(replacement, removed);
    }


    fn subscribers_snapshot(g: &DepGraph, signal: SignalId) -> Vec<BindingId> {
        g.subscriber_snapshot(signal).into_iter().collect()
    }

    #[test]
    fn add_signal_should_return_incrementing_ids() {
        let mut g = DepGraph::default();
        assert_eq!((g.add_signal(), g.add_signal()), (0, 1));
    }

    #[test]
    fn track_read_outside_tracking_scope_should_not_subscribe() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        g.track_read(s);
        assert!(subscribers_snapshot(&g, s).is_empty());
    }

    #[test]
    fn track_read_inside_tracking_scope_should_subscribe_binding() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let b = g.add_binding();
        g.begin_tracking(b);
        g.track_read(s);
        g.end_tracking();
        assert_eq!(subscribers_snapshot(&g, s), vec![b]);
    }

    #[test]
    fn track_read_twice_should_subscribe_once() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let b = g.add_binding();
        g.begin_tracking(b);
        g.track_read(s);
        g.track_read(s);
        g.end_tracking();
        assert_eq!(subscribers_snapshot(&g, s), vec![b]);
    }

    #[test]
    fn begin_tracking_should_clear_previous_dependencies() {
        let mut g = DepGraph::default();
        let s1 = g.add_signal();
        let s2 = g.add_signal();
        let b = g.add_binding();

        // First evaluation: reads s1.
        g.begin_tracking(b);
        g.track_read(s1);
        g.end_tracking();

        // Second evaluation: now it only reads s2.
        g.begin_tracking(b);
        g.track_read(s2);
        g.end_tracking();

        assert!(subscribers_snapshot(&g, s1).is_empty());
        assert_eq!(subscribers_snapshot(&g, s2), vec![b]);
    }

    #[test]
    fn untracked_scope_should_suppress_subscription() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let b = g.add_binding();

        g.begin_tracking(b);
        g.begin_tracking(UNTRACKED);
        g.track_read(s);
        g.end_tracking();
        g.end_tracking();

        assert!(subscribers_snapshot(&g, s).is_empty());
    }

    #[test]
    fn nested_tracking_should_attribute_reads_to_innermost_binding() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let outer = g.add_binding();
        let inner = g.add_binding();

        g.begin_tracking(outer);
        g.begin_tracking(inner);
        g.track_read(s);
        g.end_tracking();
        g.end_tracking();

        assert_eq!(subscribers_snapshot(&g, s), vec![inner]);
    }

    #[test]
    fn is_evaluating_is_true_only_while_a_binding_is_on_the_tracking_stack() {
        let mut g = DepGraph::default();
        let b = g.add_binding();

        assert!(!g.is_evaluating(b));
        g.begin_tracking(b);
        assert!(g.is_evaluating(b));
        g.end_tracking();
        assert!(!g.is_evaluating(b));
    }

    #[test]
    fn is_evaluating_detects_reentrant_nesting_of_the_same_binding() {
        let mut g = DepGraph::default();
        let b = g.add_binding();

        g.begin_tracking(b);
        // A reentrant call for the exact same binding (e.g. its own
        // evaluation wrote a signal it also reads) must be detectable
        // before a second `begin_tracking(b)` is even attempted.
        assert!(g.is_evaluating(b));
        g.end_tracking();
    }

    #[test]
    fn multiple_bindings_should_all_subscribe_to_shared_signal() {
        let mut g = DepGraph::default();
        let s = g.add_signal();
        let b1 = g.add_binding();
        let b2 = g.add_binding();

        g.begin_tracking(b1);
        g.track_read(s);
        g.end_tracking();
        g.begin_tracking(b2);
        g.track_read(s);
        g.end_tracking();

        assert_eq!(subscribers_snapshot(&g, s), vec![b1, b2]);
    }
}

#[cfg(test)]
mod performance_regressions {
    use super::*;
    #[test]
    fn threshold_nested_untracked_and_dependency_removal() {
        for n in [1,31,32,33,128] {
            let mut graph=DepGraph::default();
            let signals:Vec<_>=(0..n).map(|_|graph.add_signal()).collect();
            let parent=graph.add_binding();let child=graph.add_binding();
            graph.begin_tracking(parent);
            for &s in &signals {graph.track_read(s);}
            graph.begin_tracking(child);graph.track_read(signals[0]);graph.end_tracking();
            for &s in signals.iter().rev(){graph.track_read(s);}
            graph.end_tracking();
            assert_eq!(graph.dependencies[&parent],signals);
            assert_eq!(graph.subscriber_snapshot(signals[0]).into_iter().collect::<Vec<_>>(),vec![parent,child]);
            let capacity=graph.dependencies[&parent].capacity();
            graph.begin_tracking(parent);graph.end_tracking();
            assert!(graph.dependencies[&parent].is_empty());
            assert_eq!(graph.subscriber_snapshot(signals[0]).into_iter().collect::<Vec<_>>(),vec![child]);
            #[cfg(feature="perf-deps")]
            assert_eq!(graph.dependencies[&parent].capacity(),capacity);
            let _=capacity;
            graph.begin_tracking(UNTRACKED);graph.track_read(signals[0]);graph.end_tracking();
            assert_eq!(graph.subscriber_snapshot(signals[0]).into_iter().collect::<Vec<_>>(),vec![child]);
        }
    }
}
