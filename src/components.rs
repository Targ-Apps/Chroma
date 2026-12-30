//! Reactive control-flow components (`Show`, `For`).
//!
//! They mount their content exactly once (preserving inner hooks) and only
//! update what depends on the subscribed signals.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use std::cell::RefCell;

use crate::dom::{append_child_value, clear_children, document};
use crate::signals::{self, BindingTarget};

/// JavaScript truthiness for numbers: `0`, `-0` and `NaN` are falsy.
fn number_is_truthy(n: f64) -> bool {
    !(n == 0.0 || n.is_nan())
}

fn js_truthy(value: &JsValue) -> bool {
    if value.is_null() || value.is_undefined() {
        return false;
    }
    if *value == JsValue::FALSE {
        return false;
    }
    if let Some(n) = value.as_f64()
        && !number_is_truthy(n)
    {
        return false;
    }
    if let Some(s) = value.as_string()
        && s.is_empty()
    {
        return false;
    }
    true
}

fn prop_fn(props: &js_sys::Object, key: &str) -> Option<js_sys::Function> {
    js_sys::Reflect::get(props, &key.into())
        .ok()
        .and_then(|v| v.dyn_ref::<js_sys::Function>().cloned())
}

/// Formats an item for an opt-in debug diagnostic using JSON serialization.
/// Circular or otherwise unserializable values are represented by a placeholder.
fn debug_item_value(value: &JsValue) -> String {
    js_sys::JSON::stringify(value)
        .ok()
        .and_then(|serialized| serialized.as_string())
        .unwrap_or_else(|| "<unserializable>".into())
}

fn for_item_error_message(index: usize, item: &JsValue, debug: bool) -> String {
    if debug {
        format!(
            "chroma: error rendering For item at index {index} (value: {})",
            debug_item_value(item)
        )
    } else {
        "chroma: error rendering a For item".to_string()
    }
}

fn keyed_item_key(
    key_prop: &JsValue,
    item: &JsValue,
    index: usize,
) -> Result<JsValue, JsValue> {
    if let Some(key_fn) = key_prop.dyn_ref::<js_sys::Function>() {
        key_fn.call2(
            &JsValue::NULL,
            item,
            &JsValue::from_f64(index as f64),
        )
    } else if let Some(field) = key_prop.as_string() {
        js_sys::Reflect::get(item, &field.into())
    } else {
        Err(JsValue::from_str("For key must be a function or field name"))
    }
}

struct KeyedItem {
    key: Option<JsValue>,
    wrapper: web_sys::Element,
    owner: signals::OwnerId,
}

fn same_key(left: &JsValue, right: &JsValue) -> bool {
    js_sys::Object::is(left, right)
}

/// Conditional rendering: `e(Show, { when: getter, fallback: () => ... }, () => ...)`.
///
/// Mounts both branches exactly once; only toggles visibility based on `when`.
#[wasm_bindgen(js_name = Show)]
pub fn show(props: JsValue) -> Result<JsValue, JsValue> {
    let Some(props) = props.dyn_ref::<js_sys::Object>() else {
        return Err(JsValue::from_str("chroma: Show expects a props object"));
    };

    let Some(when_fn) = prop_fn(props, "when") else {
        return Err(JsValue::from_str(
            "chroma: Show requires props.when to be a getter (function)",
        ));
    };

    let doc = document()?;
    let root = doc.create_element("div")?;
    root.set_attribute("style", "display: contents")?;

    let fallback_slot = doc.create_element("div")?;
    let content_slot = doc.create_element("div")?;

    let owner = signals::create_owner();
    let mounted = signals::with_owner(owner, || -> Result<(), JsValue> {
        if let Some(fallback_fn) = prop_fn(props, "fallback") {
            let node = signals::untracked(|| fallback_fn.call0(&JsValue::NULL))?;
            append_child_value(&doc, &fallback_slot, &node)?;
        }

        let children =
            js_sys::Reflect::get(props, &"children".into()).unwrap_or(JsValue::UNDEFINED);
        if let Some(child_fn) = children.dyn_ref::<js_sys::Function>() {
            let node = signals::untracked(|| child_fn.call0(&JsValue::NULL))?;
            append_child_value(&doc, &content_slot, &node)?;
        } else {
            append_child_value(&doc, &content_slot, &children)?;
        }

        root.append_child(&fallback_slot)?;
        root.append_child(&content_slot)?;
        Ok(())
    });
    if let Err(err) = mounted {
        signals::dispose_owner(owner);
        return Err(err);
    }

    let content = content_slot.clone();
    let fallback = fallback_slot.clone();
    signals::with_owner(owner, || signals::create_binding(
        Closure::<dyn Fn() -> JsValue>::new(move || {
            let show = js_truthy(&when_fn.call0(&JsValue::NULL).unwrap_or(JsValue::UNDEFINED));
            let (content_style, fallback_style) = if show {
                ("display: contents;", "display: none;")
            } else {
                ("display: none;", "display: contents;")
            };
            content.set_attribute("style", content_style).ok();
            fallback.set_attribute("style", fallback_style).ok();
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into(),
        BindingTarget::Effect,
    ));

    Ok(root.into())
}

/// Rendering and appending share one scope. Appending a returned getter
/// (even inside an array) creates its own dynamic-child binding.
fn mount_for_item(
    doc: &web_sys::Document,
    parent: &web_sys::Element,
    render: &js_sys::Function,
    item: &JsValue,
    index: usize,
) -> Option<signals::OwnerId> {
    let owner = signals::create_owner();
    let mounted = signals::with_owner(owner, || {
        let node = match render.call1(&JsValue::NULL, item) {
            Ok(node) => node,
            Err(err) => {
                let debug = js_sys::Reflect::get(&js_sys::global(), &"__CHROMA_DEBUG__".into())
                    .ok()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false);
                let message = for_item_error_message(index, item, debug);
                crate::trace::log_error_with(&message, &err);
                return false;
            }
        };
        if let Err(err) = append_child_value(doc, parent, &node) {
            crate::trace::log_error_with("chroma: error appending a For item:", &err);
            return false;
        }
        true
    });
    if !mounted {
        signals::dispose_owner(owner);
        return None;
    }
    Some(owner)
}

/// Reactive list: `e(For, { each: getter, key?: field | (item) => key, children: (item) => node })`.
///
/// Without `key`, rebuilds children when the array read by `each` changes.
/// With `key`, retains item wrappers and their DOM while items are reordered.
#[wasm_bindgen(js_name = For)]
pub fn for_each(props: JsValue) -> Result<JsValue, JsValue> {
    let Some(props) = props.dyn_ref::<js_sys::Object>() else {
        return Err(JsValue::from_str("chroma: For expects a props object"));
    };

    let Some(each_fn) = prop_fn(props, "each") else {
        return Err(JsValue::from_str(
            "chroma: For requires props.each to be a getter (function)",
        ));
    };

    let children = js_sys::Reflect::get(props, &"children".into()).unwrap_or(JsValue::UNDEFINED);
    let Some(render_fn) = children.dyn_ref::<js_sys::Function>().cloned() else {
        return Err(JsValue::from_str(
            "chroma: For requires props.children to be a function: (item) => node",
        ));
    };

    let doc = document()?;
    let container = doc.create_element("span")?;
    container.set_attribute("style", "display: contents")?;
    let key_prop = js_sys::Reflect::get(props, &"key".into()).unwrap_or(JsValue::UNDEFINED);
    let keyed = !key_prop.is_undefined();
    let previous = RefCell::new(Vec::<KeyedItem>::new());
    let previous_unkeyed = RefCell::new(Vec::<signals::OwnerId>::new());
    let owner = signals::create_owner();

    let slot = container.clone();
    signals::with_owner(owner, || signals::create_binding(
        Closure::<dyn Fn() -> JsValue>::new(move || {
            let items = each_fn.call0(&JsValue::NULL).unwrap_or(JsValue::UNDEFINED);
            signals::untracked(|| {
                if let Some(arr) = items.dyn_ref::<js_sys::Array>() {
                    if keyed {
                        let old_items = previous.take();
                        let mut used = vec![false; old_items.len()];
                        let mut next_items = Vec::with_capacity(arr.length() as usize);

                        for (index, item) in arr.iter().enumerate() {
                            let key = match keyed_item_key(&key_prop, &item, index) {
                                Ok(key) => Some(key),
                                Err(err) => {
                                    crate::trace::log_error_with("chroma: error resolving a For key:", &err);
                                    None
                                }
                            };
                            let old_index = key.as_ref().and_then(|key| {
                                old_items.iter().enumerate().find_map(|(old_index, old)| {
                                    (!used[old_index]
                                        && old.key.as_ref().is_some_and(|old_key| same_key(old_key, key)))
                                        .then_some(old_index)
                                })
                            });

                            let (wrapper, item_owner) = if let Some(old_index) = old_index {
                                used[old_index] = true;
                                (old_items[old_index].wrapper.clone(), old_items[old_index].owner)
                            } else {
                                let wrapper = match doc.create_element("span") {
                                    Ok(wrapper) => wrapper,
                                    Err(err) => {
                                        crate::trace::log_error_with("chroma: error creating a For item:", &err);
                                        continue;
                                    }
                                };
                                wrapper.set_attribute("style", "display: contents").ok();
                                let Some(item_owner) = mount_for_item(&doc, &wrapper, &render_fn, &item, index) else {
                                    continue;
                                };
                                (wrapper, item_owner)
                            };
                            next_items.push(KeyedItem { key, wrapper, owner: item_owner });
                        }

                        for (index, old) in old_items.iter().enumerate() {
                            if !used[index] {
                                slot.remove_child(&old.wrapper).ok();
                                signals::dispose_owner(old.owner);
                            }
                        }
                        let mut anchor: Option<web_sys::Node> = None;
                        for item in next_items.iter().rev() {
                            let current: web_sys::Node = item.wrapper.clone().into();
                            // A new wrapper has no parent and no next sibling either: it must
                            // be inserted, not taken as the last child already in place.
                            let in_slot = current
                                .parent_node()
                                .is_some_and(|parent| parent.is_same_node(Some(slot.as_ref())));
                            let already_before_anchor = in_slot
                                && match (&anchor, current.next_sibling()) {
                                    (Some(anchor), Some(next)) => next.is_same_node(Some(anchor)),
                                    (None, None) => true,
                                    _ => false,
                                };
                            if !already_before_anchor
                                && let Err(err) = slot.insert_before(&current, anchor.as_ref())
                            {
                                crate::trace::log_error_with("chroma: error ordering For items:", &err);
                            }
                            anchor = Some(current);
                        }
                        *previous.borrow_mut() = next_items;
                    } else {
                        for item_owner in previous_unkeyed.take() {
                            signals::dispose_owner(item_owner);
                        }
                        clear_children(&slot);
                        let mut owners = Vec::with_capacity(arr.length() as usize);
                        for (index, item) in arr.iter().enumerate() {
                            if let Some(owner) = mount_for_item(&doc, &slot, &render_fn, &item, index) {
                                owners.push(owner);
                            }
                        }
                        *previous_unkeyed.borrow_mut() = owners;
                    }
                } else if keyed {
                    clear_children(&slot);
                    for old in previous.take() {
                        signals::dispose_owner(old.owner);
                    }
                } else {
                    clear_children(&slot);
                    for item_owner in previous_unkeyed.take() {
                        signals::dispose_owner(item_owner);
                    }
                }
            });
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into(),
        BindingTarget::Effect,
    ));

    Ok(container.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{create_signal, read_signal, write_signal};
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    fn getter_over(id: crate::graph::SignalId) -> js_sys::Function {
        Closure::<dyn Fn() -> JsValue>::new(move || read_signal(id))
            .into_js_value()
            .unchecked_into()
    }

    fn keyed_item(id: &str) -> JsValue {
        let item = js_sys::Object::new();
        js_sys::Reflect::set(&item, &"id".into(), &id.into()).unwrap();
        item.into()
    }

    fn input_nodes(root: &web_sys::Element) -> Vec<web_sys::Element> {
        let nodes = root.query_selector_all("input").unwrap();
        (0..nodes.length())
            .map(|index| nodes.item(index).unwrap().unchecked_into())
            .collect()
    }

    fn keyed_for(items: crate::graph::SignalId, field_key: bool) -> web_sys::Element {
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();
        let key: JsValue = if field_key {
            "id".into()
        } else {
            Closure::<dyn Fn(JsValue) -> JsValue>::new(|item| {
                js_sys::Reflect::get(&item, &"id".into()).unwrap()
            })
            .into_js_value()
        };
        js_sys::Reflect::set(&props, &"key".into(), &key).unwrap();
        let render: js_sys::Function =
            Closure::<dyn Fn(JsValue) -> JsValue>::new(|item| {
                let input = document().unwrap().create_element("input").unwrap();
                let id = js_sys::Reflect::get(&item, &"id".into())
                    .unwrap()
                    .as_string()
                    .unwrap();
                input.set_attribute("data-id", &id).unwrap();
                input.into()
            })
            .into_js_value()
            .unchecked_into();
        js_sys::Reflect::set(&props, &"children".into(), &render).unwrap();
        for_each(props.into()).unwrap().unchecked_into()
    }

    #[wasm_bindgen_test]
    fn show_mounts_both_branches_once_and_toggles_display_on_when_change() {
        let when = create_signal(JsValue::from_bool(true));

        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"when".into(), &getter_over(when)).unwrap();

        let content: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(|| {
            document().unwrap().create_text_node("content").into()
        })
        .into_js_value()
        .unchecked_into();
        js_sys::Reflect::set(&props, &"children".into(), &content).unwrap();

        let fallback: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(|| {
            document().unwrap().create_text_node("fallback").into()
        })
        .into_js_value()
        .unchecked_into();
        js_sys::Reflect::set(&props, &"fallback".into(), &fallback).unwrap();

        let root: web_sys::Element = show(props.into()).unwrap().unchecked_into();
        // Layout: fallback_slot is appended first, content_slot second (see `show` above).
        let fallback_slot = root.first_element_child().unwrap();
        let content_slot = root.last_element_child().unwrap();

        assert_eq!(content_slot.get_attribute("style").as_deref(), Some("display: contents;"));
        assert_eq!(fallback_slot.get_attribute("style").as_deref(), Some("display: none;"));

        write_signal(when, JsValue::from_bool(false));

        assert_eq!(content_slot.get_attribute("style").as_deref(), Some("display: none;"));
        assert_eq!(fallback_slot.get_attribute("style").as_deref(), Some("display: contents;"));
        // Both branches stay mounted — toggling only flips visibility.
        assert!(root.text_content().unwrap().contains("content"));
        assert!(root.text_content().unwrap().contains("fallback"));
    }

    #[wasm_bindgen_test]
    fn show_requires_a_when_getter() {
        let props = js_sys::Object::new();
        let err = show(props.into()).unwrap_err();
        assert!(err.as_string().unwrap().contains("when"));
    }

    #[wasm_bindgen_test]
    fn for_each_rebuilds_the_list_when_the_array_reference_changes() {
        let items = create_signal(js_sys::Array::of2(&"a".into(), &"b".into()).into());

        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();
        let render_item: js_sys::Function =
            Closure::<dyn Fn(JsValue) -> JsValue>::new(|item: JsValue| {
                document()
                    .unwrap()
                    .create_text_node(&format!("[{}]", item.as_string().unwrap()))
                    .into()
            })
            .into_js_value()
            .unchecked_into();
        js_sys::Reflect::set(&props, &"children".into(), &render_item).unwrap();

        let root: web_sys::Element = for_each(props.into()).unwrap().unchecked_into();
        assert_eq!(root.text_content().as_deref(), Some("[a][b]"));

        write_signal(
            items,
            js_sys::Array::of3(&"a".into(), &"b".into(), &"c".into()).into(),
        );
        assert_eq!(root.text_content().as_deref(), Some("[a][b][c]"));
    }

    #[wasm_bindgen_test]
    fn emptying_lists_repeatedly_releases_returned_reactive_children() {
        for keyed in [false, true] {
            let before = signals::live_scope_counts();
            let parent = signals::create_owner();
            let items = create_signal(js_sys::Array::new().into());
            let value = create_signal("visible".into());
            let props = js_sys::Object::new();
            js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();
            if keyed {
                js_sys::Reflect::set(&props, &"key".into(), &"id".into()).unwrap();
            }
            // A returned getter becomes a binding inside append_child_value,
            // after the render function itself has already returned.
            let render =
                Closure::<dyn Fn(JsValue) -> JsValue>::new(move |_| getter_over(value).into());
            js_sys::Reflect::set(&props, &"children".into(), render.as_ref()).unwrap();
            let root: web_sys::Element =
                signals::with_owner(parent, || for_each(props.into()).unwrap().unchecked_into());
            let empty = signals::live_scope_counts();
            for _ in 0..24 {
                write_signal(
                    items,
                    js_sys::Array::of2(&keyed_item("a"), &keyed_item("b")).into(),
                );
                assert_eq!(root.text_content().as_deref(), Some("visiblevisible"));
                assert_eq!(signals::live_scope_counts(), (empty.0 + 2, empty.1 + 2));
                write_signal(items, js_sys::Array::new().into());
                assert_eq!(signals::live_scope_counts(), empty);
                assert_eq!(root.text_content().as_deref(), Some(""));
            }
            signals::dispose_owner(parent);
            assert_eq!(signals::live_scope_counts(), before);
        }
    }

    #[derive(Clone, Default)]
    struct EffectCounts {
        runs: std::rc::Rc<std::cell::Cell<u32>>,
        cleanups: std::rc::Rc<std::cell::Cell<u32>>,
    }

    impl EffectCounts {
        fn track(&self, value: crate::graph::SignalId) {
            let counts = self.clone();
            let expr = Closure::<dyn Fn() -> JsValue>::new(move || {
                read_signal(value);
                counts.runs.set(counts.runs.get() + 1);
                let cleanups = counts.cleanups.clone();
                Closure::once_into_js(move || cleanups.set(cleanups.get() + 1))
            });
            signals::create_binding(expr.into_js_value().unchecked_into(), BindingTarget::Effect);
        }
    }

    #[wasm_bindgen_test]
    fn for_each_disposes_unkeyed_item_bindings_when_rebuilding_and_emptying() {
        let items = create_signal(js_sys::Array::of2(&"a".into(), &"b".into()).into());
        let value = create_signal(JsValue::from_f64(0.0));
        let counts = EffectCounts::default();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();

        let observed = counts.clone();
        let render: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(move |_| {
            observed.track(value);
            document().unwrap().create_text_node("item").into()
        })
        .into_js_value()
        .unchecked_into();
        js_sys::Reflect::set(&props, &"children".into(), &render).unwrap();

        let root: web_sys::Element = for_each(props.into()).unwrap().unchecked_into();
        assert_eq!(counts.runs.get(), 2);
        write_signal(value, JsValue::from_f64(1.0));
        assert_eq!(counts.runs.get(), 4);
        assert_eq!(counts.cleanups.get(), 2);

        write_signal(items, js_sys::Array::of1(&"a".into()).into());
        assert_eq!(counts.cleanups.get(), 4);
        assert_eq!(counts.runs.get(), 5);
        write_signal(value, JsValue::from_f64(2.0));
        assert_eq!(counts.runs.get(), 6);
        assert_eq!(counts.cleanups.get(), 5);

        write_signal(items, js_sys::Array::new().into());
        assert_eq!(counts.cleanups.get(), 6);
        write_signal(value, JsValue::from_f64(3.0));
        assert_eq!(counts.runs.get(), 6);
        assert_eq!(root.text_content().as_deref(), Some(""));

        write_signal(items, js_sys::Array::of2(&"c".into(), &"d".into()).into());
        assert_eq!(counts.runs.get(), 8);
        write_signal(value, JsValue::from_f64(4.0));
        assert_eq!(counts.runs.get(), 10);
    }

    #[wasm_bindgen_test]
    fn keyed_for_preserves_item_binding_owners_when_reordering() {
        let items = create_signal(js_sys::Array::of2(&keyed_item("a"), &keyed_item("b")).into());
        let value = create_signal(JsValue::from_f64(0.0));
        let counts = EffectCounts::default();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();
        js_sys::Reflect::set(&props, &"key".into(), &"id".into()).unwrap();

        let observed = counts.clone();
        let render: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(move |item| {
            observed.track(value);
            let id = js_sys::Reflect::get(&item, &"id".into()).unwrap();
            let node = document().unwrap().create_element("input").unwrap();
            node.set_attribute("data-id", &id.as_string().unwrap())
                .unwrap();
            node.into()
        })
        .into_js_value()
        .unchecked_into();
        js_sys::Reflect::set(&props, &"children".into(), &render).unwrap();

        let root: web_sys::Element = for_each(props.into()).unwrap().unchecked_into();
        let initial = input_nodes(&root);
        assert_eq!(counts.runs.get(), 2);
        write_signal(
            items,
            js_sys::Array::of2(&keyed_item("b"), &keyed_item("a")).into(),
        );
        let reordered = input_nodes(&root);
        assert!(reordered[0].is_same_node(Some(&initial[1])));
        assert!(reordered[1].is_same_node(Some(&initial[0])));
        assert_eq!(counts.runs.get(), 2);
        assert_eq!(counts.cleanups.get(), 0);

        write_signal(value, JsValue::from_f64(1.0));
        assert_eq!(counts.runs.get(), 4);
        assert_eq!(counts.cleanups.get(), 2);
        write_signal(items, js_sys::Array::of1(&keyed_item("a")).into());
        assert_eq!(counts.cleanups.get(), 3);
        write_signal(value, JsValue::from_f64(2.0));
        assert_eq!(counts.runs.get(), 5);
        assert_eq!(counts.cleanups.get(), 4);
    }

    #[wasm_bindgen_test]
    fn disposing_a_for_item_disposes_show_bindings_without_unmounting_on_toggle() {
        let items = create_signal(js_sys::Array::of1(&"item".into()).into());
        let when = create_signal(JsValue::TRUE);
        let value = create_signal(JsValue::from_f64(0.0));
        let counts = EffectCounts::default();

        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();
        let observed = counts.clone();
        let render: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(move |_| {
            let show_props = js_sys::Object::new();
            js_sys::Reflect::set(&show_props, &"when".into(), &getter_over(when)).unwrap();

            for (prop, text) in [("fallback", "fallback"), ("children", "content")] {
                let counts = observed.clone();
                let branch = Closure::<dyn Fn() -> JsValue>::new(move || {
                    counts.track(value);
                    document().unwrap().create_text_node(text).into()
                });
                js_sys::Reflect::set(&show_props, &prop.into(), &branch.into_js_value()).unwrap();
            }
            show(show_props.into()).unwrap()
        })
        .into_js_value()
        .unchecked_into();
        js_sys::Reflect::set(&props, &"children".into(), &render).unwrap();

        for_each(props.into()).unwrap();
        assert_eq!(counts.runs.get(), 2);
        write_signal(when, JsValue::FALSE);
        assert_eq!(counts.cleanups.get(), 0);
        write_signal(value, JsValue::from_f64(1.0));
        assert_eq!(counts.runs.get(), 4);
        assert_eq!(counts.cleanups.get(), 2);

        write_signal(items, js_sys::Array::new().into());
        assert_eq!(counts.cleanups.get(), 4);
        write_signal(value, JsValue::from_f64(2.0));
        assert_eq!(counts.runs.get(), 4);
    }

    #[wasm_bindgen_test]
    fn nested_for_created_by_show_keeps_updated_rows_under_the_outer_owner() {
        let outer_items = create_signal(js_sys::Array::of1(&"outer".into()).into());
        let inner_items = create_signal(js_sys::Array::of1(&"first".into()).into());
        let value = create_signal(JsValue::from_f64(0.0));
        let counts = EffectCounts::default();
        let outer_props = js_sys::Object::new();
        js_sys::Reflect::set(&outer_props, &"each".into(), &getter_over(outer_items)).unwrap();

        let observed = counts.clone();
        let outer_render: js_sys::Function =
            Closure::<dyn Fn(JsValue) -> JsValue>::new(move |_| {
                let show_props = js_sys::Object::new();
                js_sys::Reflect::set(
                    &show_props,
                    &"when".into(),
                    &Closure::<dyn Fn() -> JsValue>::new(|| JsValue::TRUE).into_js_value(),
                )
                .unwrap();

                let nested = observed.clone();
                let child: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
                    let inner_props = js_sys::Object::new();
                    js_sys::Reflect::set(&inner_props, &"each".into(), &getter_over(inner_items))
                        .unwrap();
                    let row_effects = nested.clone();
                    let row: js_sys::Function =
                        Closure::<dyn Fn(JsValue) -> JsValue>::new(move |_| {
                            row_effects.track(value);
                            document().unwrap().create_text_node("row").into()
                        })
                        .into_js_value()
                        .unchecked_into();
                    js_sys::Reflect::set(&inner_props, &"children".into(), &row).unwrap();
                    for_each(inner_props.into()).unwrap()
                })
                .into_js_value()
                .unchecked_into();
                js_sys::Reflect::set(&show_props, &"children".into(), &child).unwrap();
                show(show_props.into()).unwrap()
            })
            .into_js_value()
            .unchecked_into();
        js_sys::Reflect::set(&outer_props, &"children".into(), &outer_render).unwrap();

        let _root = for_each(outer_props.into()).unwrap();
        assert_eq!(counts.runs.get(), 1);
        write_signal(
            inner_items,
            js_sys::Array::of2(&"second".into(), &"third".into()).into(),
        );
        assert_eq!(counts.runs.get(), 3);
        assert_eq!(counts.cleanups.get(), 1);

        write_signal(outer_items, js_sys::Array::new().into());
        assert_eq!(counts.cleanups.get(), 3);
        write_signal(value, JsValue::from_f64(1.0));
        assert_eq!(counts.runs.get(), 3);
    }

    #[wasm_bindgen_test]
    fn for_each_reconciles_keyed_nodes_across_reorder_insert_and_delete() {
        let items = create_signal(
            js_sys::Array::of2(&keyed_item("a"), &keyed_item("b")).into(),
        );
        let root = keyed_for(items, true);
        let initial = input_nodes(&root);
        initial[0].set_attribute("data-local-state", "preserved").unwrap();

        write_signal(
            items,
            js_sys::Array::of2(&keyed_item("b"), &keyed_item("a")).into(),
        );
        let reordered = input_nodes(&root);
        assert!(reordered[0].is_same_node(Some(&initial[1])));
        assert!(reordered[1].is_same_node(Some(&initial[0])));
        assert_eq!(reordered[1].get_attribute("data-local-state").as_deref(), Some("preserved"));

        write_signal(
            items,
            js_sys::Array::of3(&keyed_item("c"), &keyed_item("b"), &keyed_item("a")).into(),
        );
        let inserted = input_nodes(&root);
        assert_eq!(inserted.len(), 3);
        assert!(inserted[1].is_same_node(Some(&initial[1])));
        assert!(inserted[2].is_same_node(Some(&initial[0])));

        write_signal(items, js_sys::Array::of1(&keyed_item("a")).into());
        let deleted = input_nodes(&root);
        assert_eq!(deleted.len(), 1);
        assert!(deleted[0].is_same_node(Some(&initial[0])));
    }

    #[wasm_bindgen_test]
    fn for_each_with_key_mounts_every_new_item_including_the_last() {
        let items = create_signal(
            js_sys::Array::of3(&keyed_item("a"), &keyed_item("b"), &keyed_item("c")).into(),
        );
        let root = keyed_for(items, true);
        let ids: Vec<String> = input_nodes(&root)
            .iter()
            .map(|node| node.get_attribute("data-id").unwrap())
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);

        write_signal(
            items,
            js_sys::Array::of2(&keyed_item("x"), &keyed_item("y")).into(),
        );
        let ids: Vec<String> = input_nodes(&root)
            .iter()
            .map(|node| node.get_attribute("data-id").unwrap())
            .collect();
        assert_eq!(ids, ["x", "y"]);
    }

    #[wasm_bindgen_test]
    fn for_each_handles_duplicate_keys_without_reusing_one_node_twice() {
        let items = create_signal(
            js_sys::Array::of2(&keyed_item("same"), &keyed_item("same")).into(),
        );
        let root = keyed_for(items, false);
        let initial = input_nodes(&root);
        assert_eq!(initial.len(), 2);

        write_signal(
            items,
            js_sys::Array::of3(
                &keyed_item("same"),
                &keyed_item("other"),
                &keyed_item("same"),
            )
            .into(),
        );
        let updated = input_nodes(&root);
        assert_eq!(updated.len(), 3);
        assert!(updated[0].is_same_node(Some(&initial[0])));
        assert!(updated[2].is_same_node(Some(&initial[1])));
    }

    #[wasm_bindgen_test]
    fn for_each_requires_an_each_getter_and_a_children_function() {
        let props = js_sys::Object::new();
        assert!(for_each(props.clone().into()).is_err());

        js_sys::Reflect::set(
            &props,
            &"each".into(),
            &getter_over(create_signal(js_sys::Array::new().into())),
        )
        .unwrap();
        assert!(for_each(props.into()).is_err()); // still missing `children`
    }

    #[wasm_bindgen_test]
    fn for_each_logs_render_errors_and_keeps_rendering_later_items() {
        assert_eq!(
            for_item_error_message(0, &JsValue::from_str("bad"), true),
            "chroma: error rendering For item at index 0 (value: \"bad\")"
        );

        let global = js_sys::global();
        let debug_key = JsValue::from_str("__CHROMA_DEBUG__");
        let had_debug = js_sys::Reflect::has(&global, &debug_key).unwrap();
        let previous_debug = js_sys::Reflect::get(&global, &debug_key).unwrap();
        let console = js_sys::Reflect::get(&global, &"console".into()).unwrap();
        let original_error = js_sys::Reflect::get(&console, &"error".into()).unwrap();
        let captured = std::rc::Rc::new(RefCell::new(Vec::<(String, String)>::new()));
        let sink = captured.clone();
        let observer = Closure::<dyn FnMut(JsValue, JsValue)>::new(move |message: JsValue, error: JsValue| {
            sink.borrow_mut().push((
                message.as_string().unwrap_or_default(),
                error.as_string().unwrap_or_default(),
            ));
        });
        js_sys::Reflect::set(&console, &"error".into(), observer.as_ref()).unwrap();

        let render_items = || {
            let items = create_signal(js_sys::Array::of2(&"bad".into(), &"good".into()).into());
            let props = js_sys::Object::new();
            js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();
            let render_item: js_sys::Function =
                Closure::<dyn Fn(JsValue) -> Result<JsValue, JsValue>>::new(|item: JsValue| {
                    if item.as_string().as_deref() == Some("bad") {
                        Err(JsValue::from_str("render failed"))
                    } else {
                        Ok(document().unwrap().create_text_node("good").into())
                    }
                })
                .into_js_value()
                .unchecked_into();
            js_sys::Reflect::set(&props, &"children".into(), &render_item).unwrap();
            let root: web_sys::Element = for_each(props.into()).unwrap().unchecked_into();
            assert_eq!(root.text_content().as_deref(), Some("good"));
        };

        js_sys::Reflect::set(&global, &debug_key, &JsValue::FALSE).unwrap();
        render_items();
        js_sys::Reflect::set(&global, &debug_key, &JsValue::TRUE).unwrap();
        render_items();

        js_sys::Reflect::set(&console, &"error".into(), &original_error).unwrap();
        if had_debug {
            js_sys::Reflect::set(&global, &debug_key, &previous_debug).unwrap();
        } else {
            js_sys::Reflect::delete_property(&global, &debug_key).unwrap();
        }
        let messages = captured.borrow();
        assert_eq!(messages.len(), 2);
        assert!(messages[0].0.contains("error rendering a For item"));
        assert!(!messages[0].0.contains("index"));
        assert!(!messages[0].0.contains("bad"));
        assert!(
            messages[1]
                .0
                .contains("For item at index 0 (value: \"bad\")")
        );
        assert_eq!(messages[0].1, "render failed");
        assert_eq!(messages[1].1, "render failed");
    }

    #[test]
    fn number_truthiness_matches_javascript() {
        assert!(!number_is_truthy(0.0));
        assert!(!number_is_truthy(-0.0));
        assert!(!number_is_truthy(f64::NAN));
        assert!(number_is_truthy(1.0));
        assert!(number_is_truthy(-1.0));
        assert!(number_is_truthy(f64::INFINITY));
    }

    #[wasm_bindgen_test]
    fn js_truthy_matches_javascript() {
        assert!(!js_truthy(&JsValue::from_f64(f64::NAN)));
        assert!(!js_truthy(&JsValue::from_f64(0.0)));
        assert!(!js_truthy(&JsValue::from_f64(-0.0)));
        assert!(!js_truthy(&JsValue::from_str("")));
        assert!(!js_truthy(&JsValue::NULL));
        assert!(!js_truthy(&JsValue::UNDEFINED));
        assert!(!js_truthy(&JsValue::FALSE));
        assert!(js_truthy(&JsValue::from_f64(1.0)));
        assert!(js_truthy(&JsValue::from_str("a")));
    }
}
