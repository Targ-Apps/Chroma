//! Reactive runtime: signal values, bindings and their re-execution.
//!
//! WASM is single-threaded, so the runtime lives in a `thread_local`.
//! Re-entrancy rule: never hold the `RUNTIME` borrow while invoking JS code
//! (a binding expression may read or write signals).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

use wasm_bindgen::prelude::*;

use crate::graph::{BindingId, DepGraph, SignalId, UNTRACKED};

pub type OwnerId = usize;
const DISPOSED_OWNER: OwnerId = OwnerId::MAX;

/// What a binding does with the result of its expression.
#[derive(Clone)]
pub enum BindingTarget {
    /// Rewrites (or removes) an attribute.
    Attribute {
        element: web_sys::Element,
        name: String,
    },
    /// Pure side effect: if the result is a function, it is stored as a
    /// cleanup and invoked before the next re-execution.
    Effect,
    /// Derived value: the result is written into the signal (useMemo).
    Memo(SignalId),
    /// Dynamic child: the expression may return DOM nodes or text.
    DynamicChild { slot: web_sys::Element },
}

struct Binding {
    expr: js_sys::Function,
    target: BindingTarget,
    cleanup: Option<js_sys::Function>,
    owner: Option<OwnerId>,
}

#[derive(Default)]
struct Owner {
    parent: Option<OwnerId>,
    bindings: Vec<BindingId>,
    children: BTreeSet<OwnerId>,
}

#[derive(Default)]
struct Runtime {
    graph: DepGraph,
    values: Vec<JsValue>,
    bindings: HashMap<BindingId, Binding>,
    owners: HashMap<OwnerId, Owner>,
    current_owner: Option<OwnerId>,
    next_owner: OwnerId,
    /// Per context: stack of active provider values.
    contexts: Vec<Vec<JsValue>>,
    /// Pending layout effects: fired once mounting finishes.
    layout_queue: Vec<(js_sys::Function, Option<OwnerId>)>,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

#[cfg(test)]
pub(crate) fn live_scope_counts() -> (usize, usize) {
    RUNTIME.with(|rt| {
        let rt = rt.borrow();
        (rt.owners.len(), rt.bindings.len())
    })
}

pub fn create_signal(initial: JsValue) -> SignalId {
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.values.push(initial);
        rt.graph.add_signal()
    })
}

impl Runtime {
    fn owner_is_live(&self) -> bool {
        self.current_owner
            .is_none_or(|owner| self.owners.contains_key(&owner))
    }
}

/// Creates a child scope under the currently active owner, if any.
pub fn create_owner() -> OwnerId {
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        let parent = rt.current_owner;
        if !rt.owner_is_live() {
            return DISPOSED_OWNER;
        }
        let owner = rt.next_owner;
        rt.next_owner += 1;
        rt.owners.insert(
            owner,
            Owner {
                parent,
                ..Owner::default()
            },
        );
        if let Some(parent) = parent.and_then(|id| rt.owners.get_mut(&id)) {
            parent.children.insert(owner);
        }
        owner
    })
}

/// Runs a callback with `owner` as the active scope for bindings it creates.
pub fn with_owner<T>(owner: OwnerId, f: impl FnOnce() -> T) -> T {
    with_owner_scope(Some(owner), f)
}

fn with_owner_scope<T>(owner: Option<OwnerId>, f: impl FnOnce() -> T) -> T {
    let previous = RUNTIME.with(|rt| std::mem::replace(&mut rt.borrow_mut().current_owner, owner));
    let result = f();
    RUNTIME.with(|rt| rt.borrow_mut().current_owner = previous);
    result
}

fn run_cleanup(cleanup: js_sys::Function) {
    if let Err(err) = untracked(|| cleanup.call0(&JsValue::NULL)) {
        crate::trace::log_error_with("chroma: error in effect cleanup:", &err);
    }
}

/// Disposes the owner and every nested owner. Bindings are detached before
/// effect cleanups run, so writes from a cleanup cannot revive the subtree.
pub fn dispose_owner(owner: OwnerId) {
    let cleanups = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        let mut pending = vec![owner];
        let mut cleanups = Vec::new();
        while let Some(owner_id) = pending.pop() {
            let Some(scope) = rt.owners.remove(&owner_id) else {
                continue;
            };
            pending.extend(scope.children);
            if let Some(parent_id) = scope.parent
                && let Some(parent) = rt.owners.get_mut(&parent_id)
            {
                parent.children.remove(&owner_id);
            }
            for binding_id in scope.bindings {
                if let Some(binding) = rt.bindings.remove(&binding_id) {
                    rt.graph.dispose_binding(binding_id);
                    if let Some(cleanup) = binding.cleanup {
                        cleanups.push((binding.owner, cleanup));
                    }
                }
            }
        }
        let Runtime {
            owners,
            layout_queue,
            ..
        } = &mut *rt;
        layout_queue.retain(|(_, owner)| owner.is_none_or(|id| owners.contains_key(&id)));
        cleanups
    });
    for (owner, cleanup) in cleanups {
        with_owner_scope(owner, || run_cleanup(cleanup));
    }
}

/// Reads the current value and, if a binding is being evaluated, registers the dependency.
pub fn read_signal(id: SignalId) -> JsValue {
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.graph.track_read(id);
        rt.values.get(id).cloned().unwrap_or(JsValue::UNDEFINED)
    })
}

/// Reads the current value without registering a dependency (for dispatch/internal use).
pub fn peek_signal(id: SignalId) -> JsValue {
    RUNTIME.with(|rt| {
        rt.borrow()
            .values
            .get(id)
            .cloned()
            .unwrap_or(JsValue::UNDEFINED)
    })
}

/// Runs `f` with tracking suppressed: inner reads do not subscribe.
pub fn untracked<T>(f: impl FnOnce() -> T) -> T {
    RUNTIME.with(|rt| rt.borrow_mut().graph.begin_tracking(UNTRACKED));
    let out = f();
    RUNTIME.with(|rt| rt.borrow_mut().graph.end_tracking());
    out
}

/// Writes the signal and re-executes its bindings. Does not notify if the
/// value did not change (`Object.is` comparison).
pub fn write_signal(id: SignalId, value: JsValue) {
    let dependents = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        let Some(slot) = rt.values.get_mut(id) else {
            crate::trace::log_error(&format!("chroma: signal {id} does not exist"));
            return Default::default();
        };
        if js_sys::Object::is(slot, &value) {
            return Default::default();
        }
        *slot = value;
        rt.graph.subscriber_snapshot(id)
    });

    for binding in dependents {
        run_binding(binding);
    }
}

/// Registers a reactive binding and runs it for the first time.
pub fn create_binding(expr: js_sys::Function, target: BindingTarget) {
    let id = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        // A cleanup or an in-flight callback can still hold a disposed scope.
        // Never let a new binding escape from it into the root scope.
        if !rt.owner_is_live() {
            return None;
        }
        let owner = rt.current_owner;
        let id = rt.graph.add_binding();
        rt.bindings.insert(
            id,
            Binding {
                expr,
                target,
                cleanup: None,
                owner,
            },
        );
        if let Some(scope) = owner.and_then(|owner| rt.owners.get_mut(&owner)) {
            scope.bindings.push(id);
        }
        Some(id)
    });
    if let Some(id) = id {
        run_binding(id);
    }
}

fn run_binding(id: BindingId) {
    // Reentrancy guard: a binding's own expression (or one of the `deps`
    // getters it reads while tracking, see `hooks::reactive_expr`) can write
    // to a signal it is itself subscribed to — e.g. passing a `useCallback`
    // result as a dependency calls it as if it were a getter, running its
    // body and, if that body calls a setter, writing back into the same
    // signal mid-evaluation. That write immediately re-triggers this exact
    // binding before it has finished its first run, which would re-trigger
    // it again, and so on: unbounded Rust-side recursion ending in a stack
    // overflow that surfaces in the browser as an opaque wasm "unreachable"
    // trap, with no indication of which component or binding caused it.
    // Detach the previous dependencies before running cleanup. Reads by the
    // cleanup stay untracked, and a write cannot re-enter its own binding.
    let state = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        if rt.graph.is_evaluating(id) {
            return Err(());
        }
        let Some(binding) = rt.bindings.get_mut(&id) else {
            return Ok(None); // a stale subscriber snapshot
        };
        let state = (
            binding.expr.clone(),
            binding.target.clone(),
            binding.cleanup.take(),
            binding.owner,
        );
        rt.graph.begin_tracking(id);
        Ok(Some(state))
    });
    let Ok(state) = state else {
        crate::trace::log_error(&format!(
            "chroma: update loop — binding #{id} wrote to a signal it depends on while still \
             evaluating, re-triggering itself before finishing. Skipped the re-entrant run to \
             avoid a stack overflow. Likely cause: a setter called unconditionally inside a \
             memo/effect body or one of its `deps` getters (e.g. a `useCallback` result passed \
             as a dependency — calling it to \"read\" it actually runs its body)."
        ));
        return;
    };
    let Some((expr, target, cleanup, owner)) = state else {
        return;
    };

    with_owner_scope(owner, || {
        if let Some(cleanup) = cleanup {
            run_cleanup(cleanup);
            if !RUNTIME.with(|rt| rt.borrow().bindings.contains_key(&id)) {
                return;
            }
        }
        match expr.call0(&JsValue::NULL) {
            Ok(value) if RUNTIME.with(|rt| rt.borrow().bindings.contains_key(&id)) => {
                untracked(|| apply_result(id, &target, value));
            }
            Ok(value) if matches!(target, BindingTarget::Effect) && value.is_function() => {
                // The effect disposed its own owner before returning a cleanup.
                run_cleanup(value.unchecked_into());
            }
            Ok(_) => {}
            Err(err) => crate::trace::log_error_with("chroma: error evaluating a binding:", &err),
        }
    });
    RUNTIME.with(|rt| rt.borrow_mut().graph.end_tracking());
}

fn apply_result(id: BindingId, target: &BindingTarget, value: JsValue) {
    match target {
        BindingTarget::Attribute { element, name } => {
            // Dynamic attribute semantics: false/null/undefined remove it.
            if value.is_null() || value.is_undefined() || value == JsValue::FALSE {
                element.remove_attribute(name).ok();
            } else if element
                .set_attribute(name, &to_display_string(&value))
                .is_err()
            {
                crate::trace::log_error(&format!("chroma: failed to set attribute '{name}'"));
            }
        }
        BindingTarget::Effect => {
            if value.is_function() {
                RUNTIME.with(|rt| {
                    if let Some(binding) = rt.borrow_mut().bindings.get_mut(&id) {
                        binding.cleanup = Some(value.unchecked_into());
                    }
                });
            }
        }
        BindingTarget::Memo(signal) => write_signal(*signal, value),
        BindingTarget::DynamicChild { slot } => {
            if let Some(doc) = slot.owner_document() {
                crate::dom::replace_slot_content(&doc, slot, &value);
            }
        }
    }
}

/// Capture the owner now, before the microtask runs outside the render scope.
/// If the item has already been removed, create_binding skips the callback.
pub(crate) fn deferred_effect(expr: js_sys::Function) -> impl FnOnce() {
    let owner = RUNTIME.with(|rt| rt.borrow().current_owner);
    move || with_owner_scope(owner, || create_binding(expr, BindingTarget::Effect))
}

/// Queues a layout effect; it will run once `render` finishes mounting.
pub fn queue_layout_effect(expr: js_sys::Function) {
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        if rt.owner_is_live() {
            let owner = rt.current_owner;
            rt.layout_queue.push((expr, owner));
        }
    });
}

/// Fires the pending layout effects (with the DOM already mounted). The loop
/// covers effects queued by components created inside another effect.
pub fn flush_layout_effects() {
    loop {
        let pending = RUNTIME.with(|rt| std::mem::take(&mut rt.borrow_mut().layout_queue));
        if pending.is_empty() {
            return;
        }
        for (expr, owner) in pending {
            // A previous effect can dispose a later entry in this snapshot.
            with_owner_scope(owner, || create_binding(expr, BindingTarget::Effect));
        }
    }
}

// --- Contexts (createContext / useContext) ----------------------------------

pub fn create_context_slot() -> usize {
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.contexts.push(Vec::new());
        rt.contexts.len() - 1
    })
}

pub fn push_context(id: usize, value: JsValue) {
    RUNTIME.with(|rt| {
        if let Some(stack) = rt.borrow_mut().contexts.get_mut(id) {
            stack.push(value);
        }
    });
}

pub fn pop_context(id: usize) {
    RUNTIME.with(|rt| {
        if let Some(stack) = rt.borrow_mut().contexts.get_mut(id) {
            stack.pop();
        }
    });
}

/// Value of the nearest active provider, if there is one.
pub fn read_context(id: usize) -> Option<JsValue> {
    RUNTIME.with(|rt| rt.borrow().contexts.get(id).and_then(|s| s.last().cloned()))
}

/// Text coercion for nodes and attributes: null/undefined render as empty.
pub fn to_display_string(value: &JsValue) -> String {
    if value.is_null() || value.is_undefined() {
        String::new()
    } else if let Some(s) = value.as_string() {
        s
    } else if let Some(n) = value.as_f64() {
        format!("{n}")
    } else if let Some(b) = value.as_bool() {
        b.to_string()
    } else {
        js_sys::JSON::stringify(value)
            .ok()
            .and_then(|s| s.as_string())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    /// Binding whose expression reads `source` (registering a dependency) and
    /// increments `counter` every time it runs.
    fn counting_binding(counter: Rc<Cell<u32>>, source: SignalId) -> js_sys::Function {
        Closure::<dyn Fn() -> JsValue>::new(move || {
            read_signal(source);
            counter.set(counter.get() + 1);
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into()
    }

    #[wasm_bindgen_test]
    fn read_signal_returns_the_stored_value() {
        let id = create_signal(JsValue::from_f64(42.0));
        assert_eq!(read_signal(id).as_f64(), Some(42.0));
    }

    #[wasm_bindgen_test]
    fn write_signal_reruns_subscribed_bindings() {
        let id = create_signal(JsValue::from_f64(0.0));
        let counter = Rc::new(Cell::new(0));
        create_binding(counting_binding(counter.clone(), id), BindingTarget::Effect);
        assert_eq!(counter.get(), 1); // initial run on creation

        write_signal(id, JsValue::from_f64(1.0));
        assert_eq!(counter.get(), 2);
    }

    #[wasm_bindgen_test]
    fn write_signal_with_an_object_is_equal_value_does_not_notify() {
        let id = create_signal(JsValue::from_f64(7.0));
        let counter = Rc::new(Cell::new(0));
        create_binding(counting_binding(counter.clone(), id), BindingTarget::Effect);
        assert_eq!(counter.get(), 1);

        write_signal(id, JsValue::from_f64(7.0)); // Object.is-equal to the current value
        assert_eq!(counter.get(), 1);
    }

    #[wasm_bindgen_test]
    fn peek_signal_does_not_register_a_dependency() {
        let id = create_signal(JsValue::from_f64(1.0));
        let counter = Rc::new(Cell::new(0));
        let c = counter.clone();
        let expr: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            peek_signal(id); // read without tracking
            c.set(c.get() + 1);
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();
        create_binding(expr, BindingTarget::Effect);
        assert_eq!(counter.get(), 1);

        write_signal(id, JsValue::from_f64(2.0));
        assert_eq!(counter.get(), 1); // never subscribed, so it never reruns
    }

    #[wasm_bindgen_test]
    fn untracked_suppresses_dependency_registration() {
        let id = create_signal(JsValue::from_f64(1.0));
        let counter = Rc::new(Cell::new(0));
        let c = counter.clone();
        let expr: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            untracked(|| read_signal(id));
            c.set(c.get() + 1);
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();
        create_binding(expr, BindingTarget::Effect);
        assert_eq!(counter.get(), 1);

        write_signal(id, JsValue::from_f64(2.0));
        assert_eq!(counter.get(), 1);
    }

    #[wasm_bindgen_test]
    fn run_binding_skips_a_reentrant_self_trigger_instead_of_recursing_forever() {
        let id = create_signal(JsValue::from_f64(0.0));
        let counter = Rc::new(Cell::new(0));
        let c = counter.clone();
        let expr: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            c.set(c.get() + 1);
            // Reads `id` (subscribing this binding), then immediately writes
            // back to it — the shape of a `useCallback` result mistakenly
            // passed as a `useMemo`/`useEffect` dependency: calling it to
            // "read" it runs its body, which may write a signal the binding
            // also depends on. Without the reentrancy guard this recurses
            // until the Rust stack overflows.
            read_signal(id);
            write_signal(id, JsValue::from_f64(1.0));
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();

        create_binding(expr, BindingTarget::Effect);

        // Exactly one run: the write from inside the expression re-triggers
        // the same binding, which the guard detects and skips instead of
        // recursing.
        assert_eq!(counter.get(), 1);
    }

    #[wasm_bindgen_test]
    fn memo_binding_writes_its_result_into_the_target_signal() {
        let source = create_signal(JsValue::from_f64(2.0));
        let memo_signal = create_signal(JsValue::UNDEFINED);
        let expr: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            JsValue::from_f64(read_signal(source).as_f64().unwrap() * 2.0)
        })
        .into_js_value()
        .unchecked_into();
        create_binding(expr, BindingTarget::Memo(memo_signal));
        assert_eq!(read_signal(memo_signal).as_f64(), Some(4.0));

        write_signal(source, JsValue::from_f64(5.0));
        assert_eq!(read_signal(memo_signal).as_f64(), Some(10.0));
    }

    #[wasm_bindgen_test]
    fn effect_cleanup_runs_before_each_re_execution() {
        let id = create_signal(JsValue::from_f64(0.0));
        let cleanups = Rc::new(Cell::new(0));
        let c = cleanups.clone();
        let expr: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            read_signal(id);
            let c = c.clone();
            Closure::once_into_js(move || {
                c.set(c.get() + 1);
            })
        })
        .into_js_value()
        .unchecked_into();
        create_binding(expr, BindingTarget::Effect);
        assert_eq!(cleanups.get(), 0);

        write_signal(id, JsValue::from_f64(1.0));
        assert_eq!(cleanups.get(), 1); // cleanup returned by the initial run

        write_signal(id, JsValue::from_f64(2.0));
        assert_eq!(cleanups.get(), 2);
    }

    #[wasm_bindgen_test]
    fn disposing_owner_runs_cleanup_and_detaches_its_bindings() {
        let id = create_signal(JsValue::from_f64(0.0));
        let owner = create_owner();
        let runs = Rc::new(Cell::new(0));
        let cleanups = Rc::new(Cell::new(0));
        let run_count = runs.clone();
        let cleanup_count = cleanups.clone();
        let expr: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            read_signal(id);
            run_count.set(run_count.get() + 1);
            let cleanup_count = cleanup_count.clone();
            Closure::once_into_js(move || cleanup_count.set(cleanup_count.get() + 1))
        })
        .into_js_value()
        .unchecked_into();
        with_owner(owner, || create_binding(expr, BindingTarget::Effect));

        write_signal(id, JsValue::from_f64(1.0));
        assert_eq!(runs.get(), 2);
        assert_eq!(cleanups.get(), 1);
        dispose_owner(owner);
        assert_eq!(cleanups.get(), 2);

        write_signal(id, JsValue::from_f64(2.0));
        assert_eq!(runs.get(), 2);
        assert_eq!(cleanups.get(), 2);
    }

    #[wasm_bindgen_test]
    fn an_effect_disposed_during_evaluation_cannot_register_orphaned_bindings() {
        let before = live_scope_counts();
        let owner = create_owner();
        let source = create_signal(JsValue::from_f64(0.0));
        let runs = Rc::new(Cell::new(0));
        let cleanups = Rc::new(Cell::new(0));
        let observed = runs.clone();
        let cleaned = cleanups.clone();
        let effect = Closure::<dyn Fn() -> JsValue>::new(move || {
            dispose_owner(owner);
            let cleaned = cleaned.clone();
            let observed = observed.clone();
            Closure::once_into_js(move || {
                cleaned.set(cleaned.get() + 1);
                create_binding(
                    counting_binding(observed.clone(), source),
                    BindingTarget::Effect,
                );
                queue_layout_effect(counting_binding(observed, source));
            })
        });
        with_owner(owner, || {
            create_binding(
                effect.into_js_value().unchecked_into(),
                BindingTarget::Effect,
            );
        });
        flush_layout_effects();
        write_signal(source, JsValue::from_f64(1.0));
        assert_eq!(cleanups.get(), 1);
        assert_eq!(runs.get(), 0);
        assert_eq!(live_scope_counts(), before);
    }

    #[wasm_bindgen_test]
    fn cleanup_write_does_not_reenter_the_binding_being_disposed() {
        let id = create_signal(JsValue::from_f64(0.0));
        let runs = Rc::new(Cell::new(0));
        let run_count = runs.clone();
        let expr: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            read_signal(id);
            run_count.set(run_count.get() + 1);
            Closure::once_into_js(move || write_signal(id, JsValue::from_f64(2.0)))
        })
        .into_js_value()
        .unchecked_into();
        create_binding(expr, BindingTarget::Effect);

        write_signal(id, JsValue::from_f64(1.0));
        assert_eq!(peek_signal(id).as_f64(), Some(2.0));
        assert_eq!(runs.get(), 2);
    }

    #[wasm_bindgen_test]
    fn owner_disposal_skips_a_binding_from_an_in_flight_signal_snapshot() {
        let id = create_signal(JsValue::from_f64(0.0));
        let killer_owner = create_owner();
        let victim_owner = create_owner();
        let victim_runs = Rc::new(Cell::new(0));
        let victim_cleanups = Rc::new(Cell::new(0));
        let victim_run_count = victim_runs.clone();
        let victim_cleanup_count = victim_cleanups.clone();
        let killer: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            if read_signal(id).as_f64().unwrap_or(0.0) > 0.0 {
                dispose_owner(victim_owner);
            }
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();
        with_owner(killer_owner, || {
            create_binding(killer, BindingTarget::Effect)
        });

        let victim: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            read_signal(id);
            victim_run_count.set(victim_run_count.get() + 1);
            let cleanup_count = victim_cleanup_count.clone();
            Closure::once_into_js(move || cleanup_count.set(cleanup_count.get() + 1))
        })
        .into_js_value()
        .unchecked_into();
        with_owner(victim_owner, || {
            create_binding(victim, BindingTarget::Effect)
        });

        write_signal(id, JsValue::from_f64(1.0));
        assert_eq!(victim_runs.get(), 1);
        assert_eq!(victim_cleanups.get(), 1);
        dispose_owner(killer_owner);
    }

    #[wasm_bindgen_test]
    fn disposing_owner_drops_queued_layout_effects_without_a_flush() {
        let owner = create_owner();
        let queued: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(|| JsValue::UNDEFINED)
            .into_js_value()
            .unchecked_into();
        let before = RUNTIME.with(|rt| rt.borrow().layout_queue.len());
        with_owner(owner, || queue_layout_effect(queued));
        assert_eq!(
            RUNTIME.with(|rt| rt.borrow().layout_queue.len()),
            before + 1
        );

        dispose_owner(owner);
        assert_eq!(RUNTIME.with(|rt| rt.borrow().layout_queue.len()), before);
    }

    #[wasm_bindgen_test]
    fn copied_layout_queue_skips_an_effect_whose_owner_was_disposed() {
        let owner = create_owner();
        let runs = Rc::new(Cell::new(0));
        let disposer: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            dispose_owner(owner);
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();
        queue_layout_effect(disposer);

        let run_count = runs.clone();
        let queued: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            run_count.set(run_count.get() + 1);
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();
        with_owner(owner, || queue_layout_effect(queued));

        flush_layout_effects();
        assert_eq!(runs.get(), 0);
    }

    #[wasm_bindgen_test]
    fn context_stack_pushes_pops_and_reads_the_nearest_active_value() {
        let id = create_context_slot();
        assert_eq!(read_context(id), None);

        push_context(id, JsValue::from_str("outer"));
        assert_eq!(read_context(id).and_then(|v| v.as_string()), Some("outer".into()));

        push_context(id, JsValue::from_str("inner"));
        assert_eq!(read_context(id).and_then(|v| v.as_string()), Some("inner".into()));

        pop_context(id);
        assert_eq!(read_context(id).and_then(|v| v.as_string()), Some("outer".into()));

        pop_context(id);
        assert_eq!(read_context(id), None);
    }

    #[wasm_bindgen_test]
    fn to_display_string_covers_every_value_kind() {
        assert_eq!(to_display_string(&JsValue::NULL), "");
        assert_eq!(to_display_string(&JsValue::UNDEFINED), "");
        assert_eq!(to_display_string(&JsValue::from_str("hi")), "hi");
        assert_eq!(to_display_string(&JsValue::from_f64(3.5)), "3.5");
        assert_eq!(to_display_string(&JsValue::from_bool(true)), "true");
    }
}

#[cfg(feature = "perf-probe")]
pub(crate) fn perf_counts() -> js_sys::Array {
    RUNTIME.with(|rt| {
        let rt=rt.borrow();
        js_sys::Array::of2(&JsValue::from_f64(rt.values.len() as f64),&JsValue::from_f64(rt.bindings.len() as f64))
    })
}
