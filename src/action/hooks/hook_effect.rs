//! `useEffect`: reactive side effects with cleanup.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use super::reactive_expr;
use crate::signals::{self, BindingTarget};

/// Reactive side effect. The first run is deferred to a microtask (after the
/// component mounts); subsequent runs are synchronous when a dependency
/// changes. If it returns a function, it is used as a cleanup before each
/// re-run.
#[wasm_bindgen(js_name = useEffect)]
pub fn hook_effect(effect: js_sys::Function, deps: JsValue) -> Result<(), JsValue> {
    let expr = reactive_expr(effect, &deps);
    let error_boundary = signals::current_error_boundary();
    let cb = Closure::once_into_js(move || {
        if error_boundary.as_ref().is_some_and(|boundary| {
            !signals::error_boundary_is_active(boundary)
                || !signals::error_boundary_is_mounted(boundary)
        }) {
            if let Some(boundary) = error_boundary {
                signals::deactivate_error_boundary(&boundary);
            }
            return;
        }
        signals::create_binding_with_boundary(expr, BindingTarget::Effect, error_boundary);
    });
    web_sys::window()
        .ok_or_else(|| JsValue::from_str("chroma: no window available"))?
        .queue_microtask(cb.unchecked_ref());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{create_signal, read_signal, write_signal};
    use js_sys::Promise;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use wasm_bindgen_futures::JsFuture;
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    async fn flush_microtasks() {
        JsFuture::from(Promise::resolve(&JsValue::NULL))
            .await
            .unwrap();
    }

    struct ConsoleErrorCapture {
        console: JsValue,
        original: JsValue,
        _observer: Closure<dyn FnMut(JsValue, JsValue)>,
        calls: Rc<RefCell<Vec<(String, String)>>>,
    }

    impl ConsoleErrorCapture {
        fn new() -> Self {
            let console = js_sys::Reflect::get(&js_sys::global(), &"console".into()).unwrap();
            let original = js_sys::Reflect::get(&console, &"error".into()).unwrap();
            let calls = Rc::new(RefCell::new(Vec::new()));
            let sink = calls.clone();
            let observer = Closure::<dyn FnMut(JsValue, JsValue)>::new(
                move |message: JsValue, error: JsValue| {
                    sink.borrow_mut().push((
                        message.as_string().unwrap_or_default(),
                        error.as_string().unwrap_or_default(),
                    ));
                },
            );
            js_sys::Reflect::set(&console, &"error".into(), observer.as_ref()).unwrap();
            Self {
                console,
                original,
                _observer: observer,
                calls,
            }
        }
    }

    impl Drop for ConsoleErrorCapture {
        fn drop(&mut self) {
            let _ = js_sys::Reflect::set(&self.console, &"error".into(), &self.original);
        }
    }

    #[wasm_bindgen_test]
    async fn first_run_is_deferred_to_a_microtask_after_mounting() {
        let id = create_signal(JsValue::from_f64(0.0));
        let ran = Rc::new(Cell::new(false));
        let r = ran.clone();
        let effect: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            read_signal(id);
            r.set(true);
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();

        hook_effect(effect, JsValue::UNDEFINED).unwrap();
        assert!(!ran.get(), "useEffect must not run synchronously");

        flush_microtasks().await;
        assert!(ran.get());
    }

    #[wasm_bindgen_test]
    async fn reruns_synchronously_on_change_and_calls_cleanup_first() {
        let id = create_signal(JsValue::from_f64(0.0));
        let runs = Rc::new(Cell::new(0));
        let cleanups = Rc::new(Cell::new(0));
        let (r, c) = (runs.clone(), cleanups.clone());

        let effect: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            read_signal(id);
            r.set(r.get() + 1);
            let c = c.clone();
            Closure::once_into_js(move || {
                c.set(c.get() + 1);
            })
        })
        .into_js_value()
        .unchecked_into();

        hook_effect(effect, JsValue::UNDEFINED).unwrap();
        assert_eq!(runs.get(), 0);

        flush_microtasks().await;
        assert_eq!(runs.get(), 1);
        assert_eq!(cleanups.get(), 0);

        write_signal(id, JsValue::from_f64(1.0));
        assert_eq!(runs.get(), 2); // synchronous re-run
        assert_eq!(cleanups.get(), 1); // cleanup from the previous run
    }

    #[wasm_bindgen_test]
    async fn effect_error_reaches_the_nearest_error_boundary_after_mount() {
        check_deferred_error(JsValue::UNDEFINED).await;
    }

    #[wasm_bindgen_test]
    async fn effect_error_with_an_explicit_empty_dependency_list_reaches_the_boundary() {
        check_deferred_error(js_sys::Array::new().into()).await;
    }

    async fn check_deferred_error(deps: JsValue) {
        let source = signals::create_signal(JsValue::from_f64(0.0));
        let runs = Rc::new(Cell::new(0));
        let seen_runs = runs.clone();
        let effect: js_sys::Function =
            Closure::<dyn Fn() -> Result<JsValue, JsValue>>::new(move || {
                signals::read_signal(source);
                seen_runs.set(seen_runs.get() + 1);
                Err(JsValue::from_str("effect failed"))
            })
            .into_js_value()
            .unchecked_into();
        let children: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            hook_effect(effect.clone(), deps.clone()).unwrap();
            crate::dom::document()
                .unwrap()
                .create_text_node("child")
                .into()
        })
        .into_js_value()
        .unchecked_into();
        let fallback: js_sys::Function =
            Closure::<dyn Fn(JsValue) -> JsValue>::new(|error: JsValue| {
                crate::dom::document()
                    .unwrap()
                    .create_text_node(&format!(
                        "caught: {}",
                        error.as_string().unwrap_or_default()
                    ))
                    .into()
            })
            .into_js_value()
            .unchecked_into();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"fallback".into(), &fallback).unwrap();
        js_sys::Reflect::set(&props, &"children".into(), &children).unwrap();

        let root: web_sys::Element = crate::components::error_boundary(props.into())
            .unwrap()
            .unchecked_into();
        let document = crate::dom::document().unwrap();
        let host = document.document_element().unwrap();
        let outer = document.create_element("div").unwrap();
        let sibling = document.create_element("p").unwrap();
        sibling.set_text_content(Some("outside boundary"));
        outer.append_child(&sibling).unwrap();
        outer.append_child(&root).unwrap();
        host.append_child(&outer).unwrap();
        assert_eq!(root.text_content().as_deref(), Some("child"));
        flush_microtasks().await;
        assert_eq!(
            root.text_content().as_deref(),
            Some("caught: effect failed")
        );
        assert!(sibling.is_connected());
        assert_eq!(sibling.text_content().as_deref(), Some("outside boundary"));
        signals::write_signal(source, JsValue::from_f64(1.0));
        assert_eq!(
            runs.get(),
            1,
            "effects inside a tripped boundary stay disabled"
        );
        host.remove_child(&outer).unwrap();
    }

    #[wasm_bindgen_test]
    async fn effect_error_without_a_boundary_keeps_the_console_diagnostic() {
        let captured = ConsoleErrorCapture::new();
        let effect: js_sys::Function = Closure::<dyn Fn() -> Result<JsValue, JsValue>>::new(|| {
            Err(JsValue::from_str("unhandled effect"))
        })
        .into_js_value()
        .unchecked_into();

        hook_effect(effect.clone(), JsValue::UNDEFINED).unwrap();
        hook_effect(effect, js_sys::Array::new().into()).unwrap();
        flush_microtasks().await;

        let calls = captured.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].0.contains("error evaluating a binding"));
        assert_eq!(calls[0].1, "unhandled effect");
        assert!(calls[1].0.contains("error in an effect/memo"));
        assert_eq!(calls[1].1, "unhandled effect");
    }

    #[wasm_bindgen_test]
    async fn queued_effect_is_skipped_when_its_boundary_is_unmounted_before_run() {
        let runs = Rc::new(Cell::new(0));
        let seen_runs = runs.clone();
        let children: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            let seen_runs = seen_runs.clone();
            let effect: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
                seen_runs.set(seen_runs.get() + 1);
                JsValue::UNDEFINED
            })
            .into_js_value()
            .unchecked_into();
            hook_effect(effect, JsValue::UNDEFINED).unwrap();
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();
        let fallback: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(|_| {
            crate::dom::document()
                .unwrap()
                .create_text_node("unavailable")
                .into()
        })
        .into_js_value()
        .unchecked_into();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"fallback".into(), &fallback).unwrap();
        js_sys::Reflect::set(&props, &"children".into(), &children).unwrap();
        let root: web_sys::Element = crate::components::error_boundary(props.into())
            .unwrap()
            .unchecked_into();
        let document = crate::dom::document().unwrap();
        let host = document.document_element().unwrap();
        host.append_child(&root).unwrap();
        host.remove_child(&root).unwrap();

        flush_microtasks().await;
        assert_eq!(
            runs.get(),
            0,
            "an effect queued for a removed boundary must not start"
        );
    }

    #[wasm_bindgen_test]
    async fn mounted_effect_is_disabled_after_its_boundary_is_removed() {
        let source = signals::create_signal(JsValue::from_f64(0.0));
        let runs = Rc::new(Cell::new(0));
        let seen_runs = runs.clone();
        let cleanups = Rc::new(Cell::new(0));
        let seen_cleanups = cleanups.clone();
        let children: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            let seen_runs = seen_runs.clone();
            let seen_cleanups = seen_cleanups.clone();
            let effect: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
                signals::read_signal(source);
                seen_runs.set(seen_runs.get() + 1);
                let counter = seen_cleanups.clone();
                Closure::<dyn Fn()>::new(move || counter.set(counter.get() + 1)).into_js_value()
            })
            .into_js_value()
            .unchecked_into();
            hook_effect(effect, JsValue::UNDEFINED).unwrap();
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into();
        let fallback: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(|_| {
            crate::dom::document()
                .unwrap()
                .create_text_node("unavailable")
                .into()
        })
        .into_js_value()
        .unchecked_into();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"fallback".into(), &fallback).unwrap();
        js_sys::Reflect::set(&props, &"children".into(), &children).unwrap();
        let root: web_sys::Element = crate::components::error_boundary(props.into())
            .unwrap()
            .unchecked_into();
        let document = crate::dom::document().unwrap();
        let host = document.document_element().unwrap();
        host.append_child(&root).unwrap();
        flush_microtasks().await;
        assert_eq!(runs.get(), 1);

        host.remove_child(&root).unwrap();
        signals::write_signal(source, JsValue::from_f64(1.0));
        signals::write_signal(source, JsValue::from_f64(2.0));
        assert_eq!(runs.get(), 1, "a removed boundary must stop its bindings");
        assert_eq!(
            cleanups.get(),
            1,
            "the final cleanup still runs exactly once"
        );
    }

    #[wasm_bindgen_test]
    async fn tripping_a_boundary_runs_sibling_effect_cleanups_once() {
        let watched = signals::create_signal(JsValue::from_f64(0.0));
        let fail = signals::create_signal(JsValue::FALSE);
        let runs = Rc::new(Cell::new(0));
        let cleanups = Rc::new(Cell::new(0));
        let children: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new({
            let runs = runs.clone();
            let cleanups = cleanups.clone();
            move || {
                let runs_for_effect = runs.clone();
                let cleanups_for_effect = cleanups.clone();
                let steady_effect: js_sys::Function =
                    Closure::<dyn Fn() -> JsValue>::new(move || {
                        signals::read_signal(watched);
                        runs_for_effect.set(runs_for_effect.get() + 1);
                        let cleanups_for_effect = cleanups_for_effect.clone();
                        Closure::once_into_js(move || {
                            cleanups_for_effect.set(cleanups_for_effect.get() + 1);
                        })
                    })
                    .into_js_value()
                    .unchecked_into();
                hook_effect(steady_effect, JsValue::UNDEFINED).unwrap();

                let failing_effect: js_sys::Function =
                    Closure::<dyn Fn() -> Result<JsValue, JsValue>>::new(move || {
                        if signals::read_signal(fail).as_bool() == Some(true) {
                            return Err(JsValue::from_str("trip boundary"));
                        }
                        Ok(JsValue::UNDEFINED)
                    })
                    .into_js_value()
                    .unchecked_into();
                hook_effect(failing_effect, JsValue::UNDEFINED).unwrap();
                JsValue::UNDEFINED
            }
        })
        .into_js_value()
        .unchecked_into();
        let fallback: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(|_| {
            crate::dom::document()
                .unwrap()
                .create_text_node("failed")
                .into()
        })
        .into_js_value()
        .unchecked_into();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"fallback".into(), &fallback).unwrap();
        js_sys::Reflect::set(&props, &"children".into(), &children).unwrap();
        let root: web_sys::Element = crate::components::error_boundary(props.into())
            .unwrap()
            .unchecked_into();
        let document = crate::dom::document().unwrap();
        let host = document.document_element().unwrap();
        host.append_child(&root).unwrap();
        flush_microtasks().await;
        assert_eq!(runs.get(), 1);

        signals::write_signal(fail, JsValue::TRUE);
        assert_eq!(cleanups.get(), 1);
        signals::write_signal(watched, JsValue::from_f64(1.0));
        assert_eq!(runs.get(), 1, "disabled effects must not re-run");
        host.remove_child(&root).unwrap();
    }

    #[wasm_bindgen_test]
    async fn cleanup_error_during_inner_boundary_teardown_reaches_the_outer_fallback() {
        let fail = signals::create_signal(JsValue::FALSE);
        let cleanup_runs = Rc::new(Cell::new(0));
        let seen_cleanup_runs = cleanup_runs.clone();
        let inner_children: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            let cleanup_runs = seen_cleanup_runs.clone();
            let cleanup: js_sys::Function =
                Closure::<dyn Fn() -> Result<JsValue, JsValue>>::new(move || {
                    cleanup_runs.set(cleanup_runs.get() + 1);
                    Err(JsValue::from_str("cleanup failed"))
                })
                .into_js_value()
                .unchecked_into();
            let effect: js_sys::Function =
                Closure::<dyn Fn() -> JsValue>::new(move || cleanup.clone().into())
                    .into_js_value()
                    .unchecked_into();
            hook_effect(effect, JsValue::UNDEFINED).unwrap();

            let failing_effect: js_sys::Function =
                Closure::<dyn Fn() -> Result<JsValue, JsValue>>::new(move || {
                    if signals::read_signal(fail).as_bool() == Some(true) {
                        Err(JsValue::from_str("inner effect failed"))
                    } else {
                        Ok(JsValue::UNDEFINED)
                    }
                })
                .into_js_value()
                .unchecked_into();
            hook_effect(failing_effect, JsValue::UNDEFINED).unwrap();
            crate::dom::document()
                .unwrap()
                .create_text_node("inner child")
                .into()
        })
        .into_js_value()
        .unchecked_into();
        let inner_fallback: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(|_| {
            crate::dom::document()
                .unwrap()
                .create_text_node("inner fallback")
                .into()
        })
        .into_js_value()
        .unchecked_into();
        let inner_props = js_sys::Object::new();
        js_sys::Reflect::set(&inner_props, &"fallback".into(), &inner_fallback).unwrap();
        js_sys::Reflect::set(&inner_props, &"children".into(), &inner_children).unwrap();
        let outer_children: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            crate::components::error_boundary(inner_props.clone().into()).unwrap()
        })
        .into_js_value()
        .unchecked_into();
        let outer_fallback: js_sys::Function =
            Closure::<dyn Fn(JsValue) -> JsValue>::new(|error: JsValue| {
                crate::dom::document()
                    .unwrap()
                    .create_text_node(&format!(
                        "outer fallback: {}",
                        error.as_string().unwrap_or_default()
                    ))
                    .into()
            })
            .into_js_value()
            .unchecked_into();
        let outer_props = js_sys::Object::new();
        js_sys::Reflect::set(&outer_props, &"fallback".into(), &outer_fallback).unwrap();
        js_sys::Reflect::set(&outer_props, &"children".into(), &outer_children).unwrap();
        let root: web_sys::Element = crate::components::error_boundary(outer_props.into())
            .unwrap()
            .unchecked_into();
        let document = crate::dom::document().unwrap();
        let host = document.document_element().unwrap();
        host.append_child(&root).unwrap();
        flush_microtasks().await;
        assert_eq!(root.text_content().as_deref(), Some("inner child"));

        signals::write_signal(fail, JsValue::TRUE);

        assert_eq!(cleanup_runs.get(), 1);
        assert_eq!(
            root.text_content().as_deref(),
            Some("outer fallback: cleanup failed")
        );
        host.remove_child(&root).unwrap();
    }
}
