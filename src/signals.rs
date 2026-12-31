//! Reactive runtime: signal values, bindings and their re-execution.
//!
//! WASM is single-threaded, so the runtime lives in a `thread_local`.
//! Re-entrancy rule: never hold the `RUNTIME` borrow while invoking JS code
//! (a binding expression may read or write signals).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::prelude::*;

use crate::graph::{BindingId, DepGraph, SignalId, UNTRACKED};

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
    expr: Option<js_sys::Function>,
    target: Option<BindingTarget>,
    cleanup: Option<js_sys::Function>,
    error_boundary: Option<ErrorBoundaryRef>,
    enabled: bool,
    #[cfg(feature = "perf-active" )]
    active: bool,
}

pub type ErrorBoundaryRef = Rc<ErrorBoundary>;

pub struct ErrorBoundary {
    slot: web_sys::Element,
    fallback: js_sys::Function,
    parent: Option<ErrorBoundaryRef>,
    tripped: Cell<bool>,
    was_connected: Cell<bool>,
}

#[derive(Default)]
struct Runtime {
    graph: DepGraph,
    values: Vec<JsValue>,
    bindings: Vec<Binding>,
    /// Per context: stack of active provider values.
    contexts: Vec<Vec<JsValue>>,
    /// Pending layout effects: fired once mounting finishes.
    layout_queue: Vec<(js_sys::Function, Option<ErrorBoundaryRef>)>,
    /// The owner of reactive work created in the current render or callback.
    error_boundary: Option<ErrorBoundaryRef>,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

pub fn create_signal(initial: JsValue) -> SignalId {
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.values.push(initial);
        rt.graph.add_signal()
    })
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
    create_binding_with_boundary(expr, target, current_error_boundary());
}

pub fn create_binding_with_boundary(
    expr: js_sys::Function,
    target: BindingTarget,
    error_boundary: Option<ErrorBoundaryRef>,
) {
    if error_boundary
        .as_ref()
        .is_some_and(|owner| owner.tripped.get())
    {
        return;
    }
    let id = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.bindings.push(Binding {
            expr: Some(expr),
            target: Some(target),
            cleanup: None,
            error_boundary,
            enabled: true,
            #[cfg(feature = "perf-active" )]
            active: false,
        });
        rt.graph.add_binding()
    });
    run_binding(id);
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
    // Detecting the binding is already on the tracking stack turns that
    // crash into a single, traceable diagnostic instead.
    #[cfg(feature = "perf-active")]
    let reentrant = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.bindings.get_mut(id).map(|b| {
            let was_active = b.active;
            b.active = true;
            was_active
        }).unwrap_or(false)
    });
    #[cfg(not(feature = "perf-active"))]
    let reentrant = RUNTIME.with(|rt| rt.borrow().graph.is_evaluating(id));
    if reentrant {
        crate::trace::log_error(&format!(
            "chroma: update loop — binding #{id} wrote to a signal it depends on while still \
             evaluating, re-triggering itself before finishing. Skipped the re-entrant run to \
             avoid a stack overflow. Likely cause: a setter called unconditionally inside a \
             memo/effect body or one of its `deps` getters (e.g. a `useCallback` result passed \
             as a dependency — calling it to \"read\" it actually runs its body)."
        ));
        return;
    }

    let Some((expr, target, error_boundary)) = RUNTIME.with(|rt| {
        let rt = rt.borrow();
        rt.bindings.get(id).and_then(|b| {
            if !b.enabled {
                return None;
            }
            Some((b.expr.clone()?, b.target.clone()?, b.error_boundary.clone()))
        })
    }) else {
        return;
    };
    if let Some(boundary) = &error_boundary
        && !error_boundary_is_active(boundary)
    {
        deactivate_error_boundary(boundary);
        return;
    }

    // Cleanup of the previous effect, outside any tracking scope.
    // Leave it attached until teardown has had a chance to run it.
    let cleanup = RUNTIME.with(|rt| rt.borrow_mut().bindings.get_mut(id)?.cleanup.take());
    if let Some(cleanup) = cleanup {
        let result = untracked(|| {
            with_error_boundary(error_boundary.clone(), || cleanup.call0(&JsValue::NULL))
        });
        if let Err(err) = result {
            report_error(&error_boundary, "chroma: error in effect cleanup:", &err);
        }
        if error_boundary
            .as_ref()
            .is_some_and(|boundary| !error_boundary_is_active(boundary))
        {
            return;
        }
    }

    // Evaluate the JS expression with the tracking scope open: every getter
    // called inside registers its dependency.
    let previous = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.graph.begin_tracking(id);
        std::mem::replace(&mut rt.error_boundary, error_boundary.clone())
    });
    let result = expr.call0(&JsValue::NULL);
    RUNTIME.with(|rt| rt.borrow_mut().graph.end_tracking());

    match result {
        Ok(_)
            if error_boundary
                .as_ref()
                .is_some_and(|boundary| !error_boundary_is_active(boundary)) => {}
        Ok(value) => apply_result(id, &target, value),
        Err(err) => {
            report_error(&error_boundary, "chroma: error evaluating a binding:", &err);
        }
    }
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.error_boundary = previous;
        #[cfg(feature = "perf-active")]
        if let Some(binding) = rt.bindings.get_mut(id) {
            binding.active = false;
        }
    });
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
                    if let Some(binding) = rt.borrow_mut().bindings.get_mut(id) {
                        if binding.enabled {
                            binding.cleanup = Some(value.unchecked_into());
                        }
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

/// Queues a layout effect; it will run once `render` finishes mounting.
pub fn queue_layout_effect(expr: js_sys::Function) {
    let boundary = current_error_boundary();
    RUNTIME.with(|rt| rt.borrow_mut().layout_queue.push((expr, boundary)));
}

/// Fires the pending layout effects (with the DOM already mounted). The loop
/// covers effects queued by components created inside another effect.
pub fn flush_layout_effects() {
    loop {
        let pending = RUNTIME.with(|rt| std::mem::take(&mut rt.borrow_mut().layout_queue));
        if pending.is_empty() {
            return;
        }
        for (expr, boundary) in pending {
            if boundary
                .as_ref()
                .is_none_or(|b| error_boundary_is_active(b) && error_boundary_is_mounted(b))
            {
                create_binding_with_boundary(expr, BindingTarget::Effect, boundary);
            } else if let Some(boundary) = boundary {
                deactivate_error_boundary(&boundary);
            }
        }
    }
}

pub fn create_error_boundary(
    slot: web_sys::Element,
    fallback: js_sys::Function,
) -> ErrorBoundaryRef {
    Rc::new(ErrorBoundary {
        slot,
        fallback,
        parent: current_error_boundary(),
        tripped: Cell::new(false),
        was_connected: Cell::new(false),
    })
}

pub fn current_error_boundary() -> Option<ErrorBoundaryRef> {
    RUNTIME.with(|rt| rt.borrow().error_boundary.clone())
}

/// A nested render can create a new effect, or return a function that creates
/// one later. Run callbacks under their original owner, even after mount.
pub fn with_error_boundary<T>(owner: Option<ErrorBoundaryRef>, f: impl FnOnce() -> T) -> T {
    let previous = RUNTIME.with(|rt| std::mem::replace(&mut rt.borrow_mut().error_boundary, owner));
    let value = f();
    RUNTIME.with(|rt| rt.borrow_mut().error_boundary = previous);
    value
}

fn ancestors(owner: &ErrorBoundaryRef) -> impl Iterator<Item = &ErrorBoundaryRef> {
    std::iter::successors(Some(owner), |owner| owner.parent.as_ref())
}

pub fn error_boundary_is_active(boundary: &ErrorBoundaryRef) -> bool {
    if ancestors(boundary).any(|ancestor| ancestor.tripped.get()) {
        return false;
    }
    // Children can render synchronously while their slot is still detached.
    error_boundary_is_mounted(boundary) || !boundary.was_connected.get()
}

pub fn error_boundary_is_mounted(boundary: &ErrorBoundaryRef) -> bool {
    let connected = boundary.slot.is_connected();
    if connected {
        boundary.was_connected.set(true);
    }
    connected
}

pub fn report_error(boundary: &Option<ErrorBoundaryRef>, message: &str, error: &JsValue) {
    let Some(owner) = boundary
        .as_ref()
        .filter(|owner| error_boundary_is_active(owner))
    else {
        crate::trace::log_error_with(message, error);
        return;
    };
    deactivate_error_boundary(owner);
    // A failing cleanup may already have replaced our parent.
    if owner
        .parent
        .as_ref()
        .is_some_and(|parent| !error_boundary_is_active(parent))
    {
        return;
    }
    crate::dom::clear_children(&owner.slot);
    let result = untracked(|| {
        with_error_boundary(owner.parent.clone(), || {
            let value = owner.fallback.call1(&JsValue::NULL, error)?;
            crate::dom::append_child_value(&crate::dom::document()?, &owner.slot, &value)
        })
    });
    if let Err(err) = result {
        report_error(
            &owner.parent,
            "chroma: error rendering ErrorBoundary fallback:",
            &err,
        );
    }
}

pub fn deactivate_error_boundary(boundary: &ErrorBoundaryRef) {
    if boundary.tripped.replace(true) {
        return;
    }
    // Disable the whole subtree before calling user cleanup. A cleanup may
    // synchronously update a signal or throw and trip the parent boundary.
    let cleanups = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        let mut cleanups = Vec::new();
        for id in 0..rt.bindings.len() {
            let binding = &mut rt.bindings[id];
            let Some(owner) = &binding.error_boundary else {
                continue;
            };
            if !ancestors(owner).any(|ancestor| Rc::ptr_eq(ancestor, boundary)) {
                continue;
            }
            binding.enabled = false;
            binding.expr = None;
            binding.target = None;
            binding.error_boundary = None;
            if let Some(cleanup) = binding.cleanup.take() {
                cleanups.push(cleanup);
            }
            rt.graph.remove_binding(id);
        }
        cleanups
    });
    for cleanup in cleanups {
        let result = untracked(|| {
            with_error_boundary(boundary.parent.clone(), || cleanup.call0(&JsValue::NULL))
        });
        if let Err(err) = result {
            report_error(&boundary.parent, "chroma: error in effect cleanup:", &err);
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
