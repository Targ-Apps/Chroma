//! Reactive runtime: signal values, bindings and their re-execution.
//!
//! WASM is single-threaded, so the runtime lives in a `thread_local`.
//! Re-entrancy rule: never hold the `RUNTIME` borrow while invoking JS code
//! (a binding expression may read or write signals), nor while dropping a
//! value that may hold an [`OwnedSignal`].
//!
//! What depends on what, and who owns whom, is in [`crate::graph`].

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;

use crate::graph::{BindingId, BindingRef, DepGraph, SignalId, State};

/// What a binding does with the result of its expression.
#[derive(Clone)]
pub enum BindingTarget {
    /// Rewrites (or removes) an attribute.
    Attribute {
        element: web_sys::Element,
        /// Attribute name, already a JS string: it crosses the boundary on every update.
        name: JsValue,
    },
    /// Pure side effect: if the result is a function, it is stored as a
    /// cleanup and invoked before the next re-execution, or when whatever
    /// created the effect is replaced.
    Effect,
    /// Derived value: the result is written into the signal (useMemo).
    Memo(OwnedSignal),
    /// Dynamic child: the expression may return DOM nodes or text.
    DynamicChild { slot: web_sys::Element },
}

struct Binding {
    /// `None` for a scope, which only owns.
    expr: Option<js_sys::Function>,
    target: BindingTarget,
    cleanup: Option<js_sys::Function>,
    /// Providers that were active when it was created: a re-run sees them too.
    context: Context,
    /// Last primitive written to the DOM, to skip writing it again.
    shown: Option<JsValue>,
}

/// Active providers, innermost first.
type Context = Option<Rc<Provided>>;

struct Provided {
    context: usize,
    value: JsValue,
    outer: Context,
}

#[derive(Default)]
struct Runtime {
    graph: DepGraph,
    values: Vec<JsValue>,
    /// By binding id.
    bindings: Vec<Option<Binding>>,
    /// Who owns the bindings created right now.
    owner: Option<BindingId>,
    context: Context,
    contexts: usize,
    /// Pending layout effects: fired once mounting finishes.
    layout_queue: Vec<BindingRef>,
    /// Nested runs, updates and mounts in progress.
    depth: u32,
    /// Nested `batch` calls in progress.
    batching: u32,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

fn with<T>(f: impl FnOnce(&mut Runtime) -> T) -> T {
    RUNTIME.with(|rt| f(&mut rt.borrow_mut()))
}

// --- Signals ----------------------------------------------------------------

/// Keeps a signal alive; the last copy to go releases its value and its id.
///
/// The getter and the setter handed to JS hold one each, so a signal lives for
/// as long as the page can reach either of them.
#[derive(Clone)]
pub struct OwnedSignal(Rc<SignalGuard>);

struct SignalGuard(SignalId);

impl OwnedSignal {
    pub fn new(initial: JsValue) -> Self {
        Self::from(create_signal(initial))
    }

    pub fn id(&self) -> SignalId {
        self.0.0
    }
}

impl From<SignalId> for OwnedSignal {
    fn from(id: SignalId) -> Self {
        Self(Rc::new(SignalGuard(id)))
    }
}

impl Drop for SignalGuard {
    fn drop(&mut self) {
        // Runs when JS collects the getter and the setter, never inside a borrow; if it ever did, leak instead of panicking.
        let value = RUNTIME.try_with(|rt| {
            let mut rt = rt.try_borrow_mut().ok()?;
            rt.graph.remove_signal(self.0);
            Some(std::mem::replace(&mut rt.values[self.0], JsValue::UNDEFINED))
        });
        drop(value);
    }
}

pub fn create_signal(initial: JsValue) -> SignalId {
    with(|rt| {
        let id = rt.graph.add_signal();
        if id == rt.values.len() {
            rt.values.push(initial);
        } else {
            rt.values[id] = initial;
        }
        id
    })
}

/// Reads the current value and, if a binding is being evaluated, registers the dependency.
pub fn read_signal(id: SignalId) -> JsValue {
    bring_memo_up_to_date(id);
    with(|rt| {
        rt.graph.track_read(id);
        rt.values.get(id).cloned().unwrap_or(JsValue::UNDEFINED)
    })
}

/// Reads the current value without registering a dependency (for dispatch/internal use).
pub fn peek_signal(id: SignalId) -> JsValue {
    bring_memo_up_to_date(id);
    with(|rt| rt.values.get(id).cloned().unwrap_or(JsValue::UNDEFINED))
}

/// The JS function that reads a signal.
pub fn getter(signal: OwnedSignal) -> JsValue {
    Closure::<dyn Fn() -> JsValue>::new(move || read_signal(signal.id())).into_js_value()
}

/// A memo is computed again when somebody reads it, not when what it depends on changes.
fn bring_memo_up_to_date(signal: SignalId) {
    if let Some(memo) = with(|rt| rt.graph.stale_memo(signal)) {
        refresh(memo);
    }
}

/// Runs `f` with tracking suppressed: inner reads do not subscribe.
pub fn untracked<T>(f: impl FnOnce() -> T) -> T {
    with(|rt| rt.graph.begin_untracked());
    let out = f();
    with(|rt| rt.graph.end_untracked());
    out
}

/// Writes the signal and brings up to date, before returning, whatever shows
/// it. Does nothing if the value did not change (`Object.is` comparison).
pub fn write_signal(id: SignalId, value: JsValue) {
    if store(id, value) {
        update();
    }
}

/// Stores the value and marks its readers. Returns whether it changed.
fn store(id: SignalId, value: JsValue) -> bool {
    let mut reentrant = Vec::new();
    // the old value is dropped out of the borrow
    let old = with(|rt| {
        let slot = rt.values.get_mut(id)?;
        if js_sys::Object::is(slot, &value) {
            return Some(None);
        }
        let old = std::mem::replace(slot, value);
        rt.graph.mark_changed(id, &mut reentrant);
        Some(Some(old))
    });
    let Some(old) = old else {
        crate::trace::log_error(&format!("chroma: signal {id} does not exist"));
        return false;
    };
    // A binding's own expression (or one of the `deps` getters it reads while
    // tracking, see `hooks::reactive_expr`) can write to a signal it reads:
    // e.g. a `useCallback` result passed as a dependency is called as if it
    // were a getter, and its body calls a setter. Running the binding again
    // from inside itself would never end, so it is reported and skipped.
    for binding in reentrant {
        crate::trace::log_error(&format!(
            "chroma: update loop — binding #{binding} wrote to a signal it depends on while still \
             evaluating, re-triggering itself before finishing. Skipped the re-entrant run to \
             avoid a stack overflow. Likely cause: a setter called unconditionally inside a \
             memo/effect body or one of its `deps` getters (e.g. a `useCallback` result passed \
             as a dependency — calling it to \"read\" it actually runs its body)."
        ));
    }
    old.is_some()
}

/// Groups writes: what depends on them is brought up to date once, when the
/// outermost `batch` ends. Reading a signal or a memo inside is always current.
pub fn batch<T>(f: impl FnOnce() -> T) -> T {
    with(|rt| rt.batching += 1);
    let out = f();
    with(|rt| rt.batching -= 1);
    update();
    out
}

/// Runs everything that is queued, unless a `batch` is open.
fn update() {
    if with(|rt| rt.batching > 0) {
        return;
    }
    nested(|| {
        while let Some(next) = with(|rt| rt.graph.next_queued()) {
            // An owner that is out of date may replace this binding: it goes first.
            for owner in with(|rt| rt.graph.stale_owners(next.id)) {
                if with(|rt| rt.graph.is_alive(owner)) {
                    refresh(owner.id);
                }
            }
            if with(|rt| rt.graph.is_alive(next)) {
                refresh(next.id);
            }
        }
    });
}

/// Brings one binding up to date, running it only if something it reads did change.
fn refresh(id: BindingId) {
    if with(|rt| rt.graph.state(id)) == State::Check {
        for signal in with(|rt| rt.graph.memos_read(id)) {
            bring_memo_up_to_date(signal);
            if with(|rt| rt.graph.state(id)) != State::Check {
                break;
            }
        }
        with(|rt| {
            if rt.graph.state(id) == State::Check {
                rt.graph.settle(id);
            }
        });
    }
    if with(|rt| rt.graph.state(id)) == State::Dirty {
        run_binding(id);
    }
}

// --- Bindings ---------------------------------------------------------------

fn register(expr: Option<js_sys::Function>, target: BindingTarget) -> BindingRef {
    with(|rt| {
        let output = match &target {
            BindingTarget::Memo(signal) => Some(signal.id()),
            _ => None,
        };
        let binding = rt.graph.add_binding(rt.owner, output);
        let data = Some(Binding { expr, target, cleanup: None, context: rt.context.clone(), shown: None });
        if binding.id == rt.bindings.len() {
            rt.bindings.push(data);
        } else {
            rt.bindings[binding.id] = data; // `None` before: `dispose` emptied it
        }
        binding
    })
}

/// Registers a reactive binding and runs it for the first time.
pub fn create_binding(expr: js_sys::Function, target: BindingTarget) {
    let binding = register(Some(expr), target);
    run_binding(binding.id);
}

/// An effect whose first run comes later: see [`run_effect`]. It belongs to
/// whoever is running now and sees its providers.
pub fn create_effect(expr: js_sys::Function) -> BindingRef {
    register(Some(expr), BindingTarget::Effect)
}

/// First run of a deferred effect, unless its component is already gone.
pub fn run_effect(effect: BindingRef) {
    if with(|rt| rt.graph.is_alive(effect)) {
        run_binding(effect.id);
    }
}

fn run_binding(id: BindingId) {
    nested(|| {
        dispose_owned(id);
        let Some((expr, target, cleanup, context)) = with(|rt| {
            let binding = rt.bindings[id].as_mut()?;
            Some((binding.expr.clone()?, binding.target.clone(), binding.cleanup.take(), binding.context.clone()))
        }) else {
            return;
        };
        // Cleanup of the previous run, outside any tracking scope.
        run_cleanup(cleanup);

        let (outer, outer_context) = with(|rt| {
            rt.graph.begin_run(id);
            (rt.owner.replace(id), std::mem::replace(&mut rt.context, context))
        });
        // Evaluate the JS expression with the tracking scope open: every getter
        // called inside registers its dependency.
        let result = expr.call0(&JsValue::NULL);
        let alive = with(|rt| {
            rt.graph.end_run(id);
            rt.bindings[id].is_some()
        });
        match result {
            // It may have been replaced by something it wrote: then nobody wants the result.
            Ok(value) if alive => apply_result(id, &target, value),
            Ok(_) => {}
            Err(err) => crate::trace::log_error_with("chroma: error evaluating a binding:", &err),
        }
        drop(with(|rt| {
            rt.owner = outer;
            std::mem::replace(&mut rt.context, outer_context)
        }));
        if !with(|rt| rt.bindings[id].is_some()) {
            dispose_owned(id);
        } else if with(|rt| {
            // Read nothing, created nothing, has nothing to clean: it will never run again.
            !rt.graph.has_reads(id) && !rt.graph.owns_any(id) && rt.bindings[id].as_ref().is_some_and(|b| b.cleanup.is_none())
        }) {
            release(vec![id], true);
        }
    });
}

fn apply_result(id: BindingId, target: &BindingTarget, value: JsValue) {
    match target {
        BindingTarget::Attribute { element, name } => {
            if same_as_shown(id, &value) {
                return;
            }
            crate::dom::set_dynamic_attribute(element, name, &value);
        }
        BindingTarget::Effect => {
            if value.is_function() {
                with(|rt| {
                    if let Some(binding) = rt.bindings[id].as_mut() {
                        binding.cleanup = Some(value.unchecked_into());
                    }
                });
            }
        }
        // Its readers are already queued (or reading it right now): no `update` here.
        BindingTarget::Memo(signal) => {
            store(signal.id(), value);
        }
        BindingTarget::DynamicChild { slot } => {
            if same_as_shown(id, &value) {
                return;
            }
            let run = with(|rt| rt.graph.run(id));
            // What is being mounted may write a signal this binding reads: then a newer run already filled the slot.
            crate::dom::replace_slot_content(slot, &value, || with(|rt| rt.graph.run(id)) == run);
        }
    }
}

/// Whether `value` is the primitive the binding already shows; remembers it otherwise.
fn same_as_shown(id: BindingId, value: &JsValue) -> bool {
    let primitive = value.is_string() || value.as_f64().is_some() || value.as_bool().is_some();
    with(|rt| {
        let Some(binding) = rt.bindings[id].as_mut() else {
            return false;
        };
        if primitive && binding.shown.as_ref() == Some(value) {
            return true;
        }
        binding.shown = primitive.then(|| value.clone());
        false
    })
}

// --- Ownership --------------------------------------------------------------

/// Owner of whatever one item of a list, or one mounted tree, creates.
#[derive(Clone, Copy)]
pub struct Scope(BindingRef);

/// An empty scope that belongs to whoever is running now.
pub fn create_scope() -> Scope {
    Scope(register(None, BindingTarget::Effect))
}

/// An empty scope that belongs to nobody: it lasts until it is disposed.
pub fn create_root() -> Scope {
    let owner = with(|rt| rt.owner.take());
    let scope = create_scope();
    with(|rt| rt.owner = owner);
    scope
}

impl Scope {
    /// Runs `f`, without tracking, so that what it creates belongs to the scope.
    pub fn run<T>(self, f: impl FnOnce() -> T) -> T {
        let outer = with(|rt| rt.owner.replace(self.0.id));
        let out = untracked(f);
        with(|rt| rt.owner = outer);
        out
    }

    /// A scope inside this one, for something that comes and goes on its own.
    pub fn child(self) -> Scope {
        self.run(create_scope)
    }

    /// Disposes what the scope owns and the scope itself.
    pub fn dispose(self) {
        if with(|rt| rt.graph.is_alive(self.0)) {
            nested(|| {
                dispose_owned(self.0.id);
                release(vec![self.0.id], true);
            });
        }
    }

    /// Disposes what the scope owns; it can be used again.
    pub fn clear(self) {
        if with(|rt| rt.graph.is_alive(self.0)) {
            nested(|| dispose_owned(self.0.id));
        }
    }
}

/// Disposes everything a binding created, running the cleanups.
fn dispose_owned(id: BindingId) {
    if with(|rt| rt.graph.owns_any(id)) {
        let dead = with(|rt| rt.graph.take_owned(id));
        release(dead, false);
    }
}

/// Drops the data of bindings the graph already disposed (or disposes them now, with `kill`) and runs their cleanups.
fn release(ids: Vec<BindingId>, kill: bool) {
    // Taken out first and dropped at the end: a binding may hold the last reference to a signal.
    let dead: Vec<Binding> = with(|rt| {
        ids.into_iter()
            .filter_map(|id| {
                if kill {
                    rt.graph.kill(id);
                }
                rt.bindings[id].take()
            })
            .collect()
    });
    for binding in &dead {
        run_cleanup(binding.cleanup.clone());
    }
}

fn run_cleanup(cleanup: Option<js_sys::Function>) {
    let Some(cleanup) = cleanup else {
        return;
    };
    let owner = with(|rt| rt.owner.take());
    if let Err(err) = untracked(|| cleanup.call0(&JsValue::NULL)) {
        crate::trace::log_error_with("chroma: error in effect cleanup:", &err);
    }
    with(|rt| rt.owner = owner);
}

/// Runs `f` as part of an update. When the outermost one ends, the DOM is
/// complete: the pending layout effects run and dead ids become reusable.
pub fn nested<T>(f: impl FnOnce() -> T) -> T {
    with(|rt| rt.depth += 1);
    let out = f();
    if with(|rt| rt.depth == 1) {
        flush_layout_effects();
        with(|rt| {
            if rt.depth == 1 {
                rt.graph.reap();
            }
        });
    }
    with(|rt| rt.depth -= 1);
    out
}

/// Queues a layout effect; it will run once the tree it belongs to is mounted.
pub fn queue_layout_effect(expr: js_sys::Function) {
    let effect = create_effect(expr);
    with(|rt| rt.layout_queue.push(effect));
}

/// Fires the pending layout effects (with the DOM already mounted). The loop
/// covers effects queued by components created inside another effect.
pub fn flush_layout_effects() {
    loop {
        let pending = with(|rt| std::mem::take(&mut rt.layout_queue));
        if pending.is_empty() {
            return;
        }
        for effect in pending {
            run_effect(effect);
        }
    }
}

// --- Contexts (createContext / useContext) ----------------------------------

pub fn create_context_slot() -> usize {
    with(|rt| {
        rt.contexts += 1;
        rt.contexts - 1
    })
}

/// Runs `f` with `value` provided for context `id`.
pub fn provide<T>(id: usize, value: JsValue, f: impl FnOnce() -> T) -> T {
    let outer = with(|rt| {
        let outer = rt.context.clone();
        rt.context = Some(Rc::new(Provided { context: id, value, outer: outer.clone() }));
        outer
    });
    let out = f();
    drop(with(|rt| std::mem::replace(&mut rt.context, outer)));
    out
}

/// Value of the nearest active provider, if there is one.
pub fn read_context(id: usize) -> Option<JsValue> {
    with(|rt| {
        let mut level = rt.context.as_deref();
        while let Some(provided) = level {
            if provided.context == id {
                return Some(provided.value.clone());
            }
            level = provided.outer.as_deref();
        }
        None
    })
}

/// `[signals, bindings]` in use, to look for leaks.
#[cfg(any(test, feature = "perf-probe"))]
pub(crate) fn counts() -> [usize; 2] {
    with(|rt| rt.graph.counts())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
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
        create_binding(expr, BindingTarget::Memo(memo_signal.into()));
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
    fn the_nearest_provider_wins_and_ends_with_its_scope() {
        let id = create_context_slot();
        let seen = || read_context(id).and_then(|v| v.as_string());
        assert_eq!(seen(), None);
        provide(id, "outer".into(), || {
            assert_eq!(seen().as_deref(), Some("outer"));
            provide(id, "inner".into(), || assert_eq!(seen().as_deref(), Some("inner")));
            assert_eq!(seen().as_deref(), Some("outer"));
        });
        assert_eq!(seen(), None);
    }

    fn function(f: impl Fn() -> JsValue + 'static) -> js_sys::Function {
        Closure::<dyn Fn() -> JsValue>::new(f).into_js_value().unchecked_into()
    }

    fn number(id: SignalId) -> f64 {
        read_signal(id).as_f64().unwrap()
    }

    fn memo(f: impl Fn() -> f64 + 'static) -> SignalId {
        let output = create_signal(JsValue::UNDEFINED);
        create_binding(function(move || f().into()), BindingTarget::Memo(output.into()));
        output
    }

    #[wasm_bindgen_test]
    fn a_rerun_silences_what_the_previous_run_created_and_runs_its_cleanups() {
        let (outer, inner) = (create_signal(0.into()), create_signal(0.into()));
        let (runs, cleanups) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (r, c) = (runs.clone(), cleanups.clone());
        create_binding(
            function(move || {
                read_signal(outer);
                let (r, c) = (r.clone(), c.clone());
                create_binding(
                    function(move || {
                        read_signal(inner);
                        r.set(r.get() + 1);
                        let c = c.clone();
                        Closure::once_into_js(move || c.set(c.get() + 1))
                    }),
                    BindingTarget::Effect,
                );
                JsValue::UNDEFINED
            }),
            BindingTarget::Effect,
        );
        for i in 1..=10 {
            write_signal(outer, i.into());
        }
        assert_eq!((runs.get(), cleanups.get()), (11, 10));
        write_signal(inner, 1.into());
        assert_eq!(runs.get(), 12, "only the last one is listening");
    }

    #[wasm_bindgen_test]
    fn one_write_runs_a_reader_once_however_many_memos_it_goes_through() {
        let source = create_signal(1.into());
        let (double, triple) = (memo(move || number(source) * 2.0), memo(move || number(source) * 3.0));
        let sum = memo(move || number(double) + number(triple));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        create_binding(
            function(move || {
                s.borrow_mut().push(number(source) + number(sum));
                JsValue::UNDEFINED
            }),
            BindingTarget::Effect,
        );
        write_signal(source, 2.into());
        assert_eq!(*seen.borrow(), [6.0, 12.0], "never a mix of old and new values");
    }

    #[wasm_bindgen_test]
    fn a_memo_that_gives_the_same_value_does_not_run_its_readers() {
        let source = create_signal(1.into());
        let positive = memo(move || if number(source) > 0.0 { 1.0 } else { 0.0 });
        let counter = Rc::new(Cell::new(0));
        create_binding(counting_binding(counter.clone(), positive), BindingTarget::Effect);
        write_signal(source, 2.into());
        assert_eq!(counter.get(), 1);
        write_signal(source, (-2).into());
        assert_eq!(counter.get(), 2);
    }

    #[wasm_bindgen_test]
    fn a_memo_nobody_reads_is_not_computed_until_it_is_read() {
        let source = create_signal(1.into());
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let output = memo(move || {
            r.set(r.get() + 1);
            number(source) * 2.0
        });
        for i in 2..10 {
            write_signal(source, i.into());
        }
        assert_eq!(runs.get(), 1);
        assert_eq!(peek_signal(output).as_f64(), Some(18.0));
        assert_eq!(runs.get(), 2);
    }

    #[wasm_bindgen_test]
    fn an_owner_out_of_date_goes_before_what_it_would_replace() {
        let item = create_signal(1.into());
        let errors = Rc::new(Cell::new(0));
        let e = errors.clone();
        // the child subscribes before its owner does, so it is queued first
        create_binding(
            function(move || {
                let e = e.clone();
                if peek_signal(item).is_null() {
                    read_signal(item);
                    return JsValue::UNDEFINED;
                }
                create_binding(
                    function(move || {
                        if read_signal(item).is_null() {
                            e.set(e.get() + 1);
                        }
                        JsValue::UNDEFINED
                    }),
                    BindingTarget::Effect,
                );
                read_signal(item);
                JsValue::UNDEFINED
            }),
            BindingTarget::Effect,
        );
        write_signal(item, JsValue::NULL);
        assert_eq!(errors.get(), 0);
    }

    #[wasm_bindgen_test]
    fn batch_updates_once_and_reads_inside_are_current() {
        let (a, b) = (create_signal(1.into()), create_signal(1.into()));
        let sum = memo(move || number(a) + number(b));
        let counter = Rc::new(Cell::new(0));
        create_binding(counting_binding(counter.clone(), sum), BindingTarget::Effect);
        batch(|| {
            write_signal(a, 2.into());
            batch(|| write_signal(b, 2.into()));
            assert_eq!(peek_signal(sum).as_f64(), Some(4.0));
            assert_eq!(counter.get(), 1);
        });
        assert_eq!(counter.get(), 2);
    }

    #[wasm_bindgen_test]
    fn a_rerun_sees_the_providers_it_was_created_under() {
        let id = create_context_slot();
        let source = create_signal(0.into());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        provide(id, "theme".into(), || {
            create_binding(
                function(move || {
                    read_signal(source);
                    s.borrow_mut().push(read_context(id).and_then(|v| v.as_string()));
                    JsValue::UNDEFINED
                }),
                BindingTarget::Effect,
            );
        });
        write_signal(source, 1.into());
        assert_eq!(*seen.borrow(), [Some("theme".to_owned()), Some("theme".to_owned())]);
    }

    #[wasm_bindgen_test]
    fn bindings_and_signals_do_not_pile_up() {
        let page = create_signal(0.into());
        create_binding(
            function(move || {
                read_signal(page);
                for _ in 0..5 {
                    let signal = OwnedSignal::new(1.into());
                    let id = signal.id();
                    create_binding(
                        function(move || {
                            read_signal(id);
                            JsValue::UNDEFINED
                        }),
                        BindingTarget::Memo(signal),
                    );
                }
                JsValue::UNDEFINED
            }),
            BindingTarget::Effect,
        );
        let before = counts();
        for i in 1..50 {
            write_signal(page, i.into());
        }
        assert_eq!(counts(), before);
    }

    #[wasm_bindgen_test]
    fn a_layout_effect_queued_by_an_update_runs_when_the_update_ends() {
        let page = create_signal(0.into());
        let ran = Rc::new(Cell::new(0));
        let r = ran.clone();
        create_binding(
            function(move || {
                read_signal(page);
                let r = r.clone();
                queue_layout_effect(function(move || {
                    r.set(r.get() + 1);
                    JsValue::UNDEFINED
                }));
                JsValue::UNDEFINED
            }),
            BindingTarget::Effect,
        );
        write_signal(page, 1.into());
        assert_eq!(ran.get(), 2);
    }
}
