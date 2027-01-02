//! Reactive control-flow components (`Show`, `For`).
//!
//! They mount their content exactly once (preserving inner hooks) and only
//! update what depends on the subscribed signals.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

use crate::dom::{append_child_value, clear_children, create_slot, document};
use crate::signals::{self, BindingTarget, Scope};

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
    } else if key_prop.is_string() {
        js_sys::Reflect::get(item, key_prop)
    } else {
        Err(JsValue::from_str("For key must be a function or field name"))
    }
}

/// A key read once into Rust, so that comparing keys does not go through JS.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Text(String),
    /// Bits of the number: like `Object.is`, tells `0` from `-0` and finds `NaN`.
    Number(u64),
    /// Any other value: position in [`KeyTable::others`].
    Other(usize),
    /// The key could not be read: equal to nothing, this item is always drawn again.
    Missing,
}

/// Keys that are not text or numbers (objects, `null`...), compared with `Object.is`.
#[derive(Default)]
struct KeyTable {
    others: Vec<JsValue>,
}

impl KeyTable {
    fn key(&mut self, value: JsValue) -> Key {
        if let Some(text) = value.as_string() {
            return Key::Text(text);
        }
        if let Some(number) = value.as_f64() {
            return Key::Number(if number.is_nan() { f64::NAN.to_bits() } else { number.to_bits() });
        }
        let known = self.others.iter().position(|other| js_sys::Object::is(other, &value));
        Key::Other(known.unwrap_or_else(|| {
            self.others.push(value);
            self.others.len() - 1
        }))
    }
}

struct KeyedItem {
    key: Key,
    wrapper: web_sys::Element,
    scope: Scope,
}

/// For each new item, the old one whose node it takes: same key, and the n-th
/// of a repeated key takes the n-th.
fn match_keys(old: &[Key], new: &[Key]) -> Vec<Option<usize>> {
    let same = |a: &Key, b: &Key| a == b && *a != Key::Missing;
    let mut sources = vec![None; new.len()];
    // Most changes touch one place of the list: what is equal at both ends needs no map.
    let start = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    for (index, source) in sources.iter_mut().enumerate().take(start) {
        *source = Some(index);
    }
    for back in 1..=end {
        sources[new.len() - back] = Some(old.len() - back);
    }
    let (old_end, new_end) = (old.len() - end, new.len() - end);
    if start < old_end && start < new_end {
        // key -> first position left; `next` chains the repeated ones
        let mut first: HashMap<&Key, usize> = HashMap::with_capacity(old_end - start);
        let mut next = vec![usize::MAX; old.len()];
        for index in (start..old_end).rev() {
            if old[index] != Key::Missing
                && let Some(later) = first.insert(&old[index], index)
            {
                next[index] = later;
            }
        }
        for index in start..new_end {
            if let Some(position) = first.get_mut(&new[index])
                && *position != usize::MAX
            {
                sources[index] = Some(*position);
                *position = next[*position];
            }
        }
    }
    sources
}

/// Which items can stay where they are: the longest run of them that keeps its
/// order. Moving only the others is the least the DOM can be asked to do.
fn in_place(sources: &[Option<usize>]) -> Vec<bool> {
    let mut stay = vec![false; sources.len()];
    // tails[n]: the item that ends the best run of length n + 1 so far
    let mut tails: Vec<usize> = Vec::new();
    let mut previous = vec![usize::MAX; sources.len()];
    for (index, source) in sources.iter().enumerate() {
        let Some(source) = source else {
            continue;
        };
        let length = tails.partition_point(|&tail| sources[tail].is_some_and(|s| s < *source));
        if length > 0 {
            previous[index] = tails[length - 1];
        }
        if length == tails.len() {
            tails.push(index);
        } else {
            tails[length] = index;
        }
    }
    let mut last = tails.last().copied().unwrap_or(usize::MAX);
    while last != usize::MAX {
        stay[last] = true;
        last = previous[last];
    }
    stay
}

/// Draws one item into `parent`; an error is logged and leaves the item empty.
fn render_item(doc: &web_sys::Document, parent: &web_sys::Node, render_fn: &js_sys::Function, item: &JsValue, index: usize) {
    match render_fn.call1(&JsValue::NULL, item) {
        Ok(node) => {
            if let Err(err) = append_child_value(doc, parent, &node) {
                crate::trace::log_error_with("chroma: error appending a For item:", &err);
            }
        }
        Err(err) => {
            let debug = js_sys::Reflect::get(&js_sys::global(), &"__CHROMA_DEBUG__".into())
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            crate::trace::log_error_with(&for_item_error_message(index, item, debug), &err);
        }
    }
}

/// A list with `key`: what is on screen and the scope that owns it.
struct KeyedList {
    slot: web_sys::Element,
    scope: Scope,
    keys: KeyTable,
    items: Vec<KeyedItem>,
}

impl KeyedList {
    fn clear(&mut self) {
        clear_children(&self.slot);
        self.scope.clear();
        self.items.clear();
        self.keys = KeyTable::default();
    }

    fn update(&mut self, key_prop: &JsValue, render_fn: &js_sys::Function, values: &js_sys::Array) -> Result<(), JsValue> {
        let doc = document()?;
        let values = values.to_vec();
        let mut new_keys = Vec::with_capacity(values.len());
        for (index, value) in values.iter().enumerate() {
            new_keys.push(match keyed_item_key(key_prop, value, index) {
                Ok(key) => self.keys.key(key),
                Err(err) => {
                    crate::trace::log_error_with("chroma: error resolving a For key:", &err);
                    Key::Missing
                }
            });
        }
        let old_keys: Vec<Key> = self.items.iter().map(|item| item.key.clone()).collect();
        let sources = match_keys(&old_keys, &new_keys);
        if sources.iter().all(Option::is_none) {
            self.clear();
            // `clear` forgot the keys that are not text or numbers: read them again
            for (key, (index, value)) in new_keys.iter_mut().zip(values.iter().enumerate()) {
                if matches!(key, Key::Other(_))
                    && let Ok(value) = keyed_item_key(key_prop, value, index)
                {
                    *key = self.keys.key(value);
                }
            }
        }

        let mut old: Vec<Option<KeyedItem>> = std::mem::take(&mut self.items).into_iter().map(Some).collect();
        let mut kept = vec![false; old.len()];
        for source in sources.iter().flatten() {
            kept[*source] = true;
        }
        for (item, _) in old.iter_mut().zip(&kept).filter(|(_, kept)| !**kept) {
            if let Some(item) = item.take() {
                item.wrapper.remove();
                item.scope.dispose();
            }
        }

        let stay = in_place(&sources);
        let mut items = Vec::with_capacity(new_keys.len());
        for (index, (key, source)) in new_keys.into_iter().zip(&sources).enumerate() {
            if let Some(item) = source.and_then(|source| old[source].take()) {
                items.push(item);
                continue;
            }
            let wrapper = create_slot()?;
            let scope = self.scope.child();
            scope.run(|| render_item(&doc, &wrapper, render_fn, &values[index], index));
            items.push(KeyedItem { key, wrapper, scope });
        }

        // Left to right, new neighbours travel together in a fragment.
        let mut end = items.len();
        let mut anchor: Option<web_sys::Node> = None;
        while end > 0 {
            let index = end - 1;
            if stay[index] {
                anchor = Some(items[index].wrapper.clone().into());
                end = index;
                continue;
            }
            let start = (0..index).rev().take_while(|&i| !stay[i]).last().unwrap_or(index);
            let group: web_sys::Node = if end - start == 1 {
                items[index].wrapper.clone().into()
            } else {
                let group = doc.create_document_fragment();
                for item in &items[start..end] {
                    group.append_child(&item.wrapper)?;
                }
                group.into()
            };
            self.slot.insert_before(&group, anchor.as_ref())?;
            anchor = Some(items[start].wrapper.clone().into());
            end = start;
        }
        self.items = items;
        Ok(())
    }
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

    if let Some(fallback_fn) = prop_fn(props, "fallback") {
        let node = signals::untracked(|| fallback_fn.call0(&JsValue::NULL))?;
        append_child_value(&doc, &fallback_slot, &node)?;
    }

    let children = js_sys::Reflect::get(props, &"children".into()).unwrap_or(JsValue::UNDEFINED);
    if let Some(child_fn) = children.dyn_ref::<js_sys::Function>() {
        let node = signals::untracked(|| child_fn.call0(&JsValue::NULL))?;
        append_child_value(&doc, &content_slot, &node)?;
    } else {
        append_child_value(&doc, &content_slot, &children)?;
    }

    root.append_child(&fallback_slot)?;
    root.append_child(&content_slot)?;

    let content = content_slot.clone();
    let fallback = fallback_slot.clone();
    signals::create_binding(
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
    );

    Ok(root.into())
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

    let container = create_slot()?;
    let key_prop = js_sys::Reflect::get(props, &"key".into()).unwrap_or(JsValue::UNDEFINED);
    let read = move || each_fn.call0(&JsValue::NULL).unwrap_or(JsValue::UNDEFINED);

    let update: Box<dyn Fn()> = if key_prop.is_undefined() {
        let slot = container.clone();
        // The items belong to this binding: every run replaces them all.
        Box::new(move || {
            let items = read();
            signals::untracked(|| {
                let Some(items) = items.dyn_ref::<js_sys::Array>() else {
                    return clear_children(&slot);
                };
                let Ok(doc) = document() else {
                    return;
                };
                let content = doc.create_document_fragment();
                for (index, item) in items.iter().enumerate() {
                    render_item(&doc, &content, &render_fn, &item, index);
                }
                clear_children(&slot);
                slot.append_child(&content).ok();
            });
        })
    } else {
        // The items outlive a run, so they belong to a scope next to the binding.
        let list = RefCell::new(KeyedList {
            slot: container.clone(),
            scope: signals::create_scope(),
            keys: KeyTable::default(),
            items: Vec::new(),
        });
        Box::new(move || {
            let items = read();
            signals::untracked(|| {
                // An item that changes the list while it is drawn would find it half done.
                let Ok(mut list) = list.try_borrow_mut() else {
                    crate::trace::log_error("chroma: a For item changed the list it is being drawn in; the change was skipped");
                    return;
                };
                match items.dyn_ref::<js_sys::Array>() {
                    Some(items) => {
                        if let Err(err) = list.update(&key_prop, &render_fn, items) {
                            crate::trace::log_error_with("chroma: error ordering For items:", &err);
                        }
                    }
                    None => list.clear(),
                }
            });
        })
    };
    signals::create_binding(
        Closure::<dyn Fn() -> JsValue>::new(move || {
            update();
            JsValue::UNDEFINED
        })
        .into_js_value()
        .unchecked_into(),
        BindingTarget::Effect,
    );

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

    fn texts(keys: &[&str]) -> Vec<Key> {
        keys.iter().map(|key| if key.is_empty() { Key::Missing } else { Key::Text((*key).into()) }).collect()
    }

    #[test]
    fn keys_match_by_order_of_appearance() {
        let sources = |old: &[&str], new: &[&str]| match_keys(&texts(old), &texts(new));
        assert_eq!(sources(&[], &["a"]), [None]);
        assert_eq!(sources(&["a", "b", "c"], &["a", "x", "b", "c"]), [Some(0), None, Some(1), Some(2)]);
        assert_eq!(sources(&["a", "b", "c"], &["c", "b", "a"]), [Some(2), Some(1), Some(0)]);
        assert_eq!(sources(&["s", "s"], &["s", "o", "s"]), [Some(0), None, Some(1)]);
        assert_eq!(sources(&["x", "s", "s", "y"], &["y", "s", "s", "s"]), [Some(3), Some(1), Some(2), None]);
        assert_eq!(sources(&["", "a"], &["", "a"]), [None, Some(1)], "a key that failed matches nothing");
    }

    #[test]
    fn only_the_items_out_of_order_move() {
        let moved = |sources: &[Option<usize>]| in_place(sources).iter().filter(|stay| !**stay).count();
        assert_eq!(moved(&[Some(0), Some(1), Some(2)]), 0);
        assert_eq!(moved(&[Some(3), Some(0), Some(1), Some(2)]), 1);
        assert_eq!(moved(&[Some(0), Some(8), Some(2), Some(3), Some(1), Some(9)]), 2);
        assert_eq!(moved(&[None, Some(0), None]), 2);
        assert!(in_place(&[]).is_empty());
    }

    #[wasm_bindgen_test]
    fn keyed_lists_end_in_the_right_order_whatever_the_change() {
        let items = create_signal(js_sys::Array::new().into());
        let root = keyed_for(items, true);
        let mut seed = 11u64;
        let mut random = |below: u64| {
            seed = seed * 16807 % 2_147_483_647;
            seed % below
        };
        for _ in 0..200 {
            let mut ids: Vec<u64> = (0..12).collect();
            for i in (1..ids.len()).rev() {
                ids.swap(i, random(i as u64 + 1) as usize);
            }
            ids.truncate(random(13) as usize);
            let expected: Vec<String> = ids.iter().map(u64::to_string).collect();
            write_signal(items, expected.iter().map(|id| keyed_item(id)).collect::<js_sys::Array>().into());
            let shown: Vec<String> = input_nodes(&root).iter().map(|n| n.get_attribute("data-id").unwrap()).collect();
            assert_eq!(shown, expected);
        }
    }

    #[wasm_bindgen_test]
    fn object_keys_keep_their_node() {
        let (a, b): (JsValue, JsValue) = (js_sys::Object::new().into(), js_sys::Object::new().into());
        let items = create_signal(js_sys::Array::of2(&a, &b).into());
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();
        let itself = Closure::<dyn Fn(JsValue) -> JsValue>::new(|item| item).into_js_value();
        js_sys::Reflect::set(&props, &"key".into(), &itself).unwrap();
        let input = Closure::<dyn Fn() -> JsValue>::new(|| document().unwrap().create_element("input").unwrap().into()).into_js_value();
        js_sys::Reflect::set(&props, &"children".into(), &input).unwrap();
        let root: web_sys::Element = for_each(props.into()).unwrap().unchecked_into();
        let before = input_nodes(&root);
        write_signal(items, js_sys::Array::of2(&b, &a).into());
        let after = input_nodes(&root);
        assert!(after[0].is_same_node(Some(&before[1])) && after[1].is_same_node(Some(&before[0])));
    }

    /// A list whose items read `shared` and count their runs and cleanups.
    fn counted_list(items: crate::graph::SignalId, shared: crate::graph::SignalId, keyed: bool) -> std::rc::Rc<std::cell::Cell<[u32; 2]>> {
        let counts = std::rc::Rc::new(std::cell::Cell::new([0, 0]));
        let c = counts.clone();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"each".into(), &getter_over(items)).unwrap();
        if keyed {
            js_sys::Reflect::set(&props, &"key".into(), &"id".into()).unwrap();
        }
        let render = Closure::<dyn Fn() -> JsValue>::new(move || {
            let c = c.clone();
            signals::create_binding(
                Closure::<dyn Fn() -> JsValue>::new(move || {
                    read_signal(shared);
                    c.set([c.get()[0] + 1, c.get()[1]]);
                    let c = c.clone();
                    Closure::once_into_js(move || c.set([c.get()[0], c.get()[1] + 1]))
                })
                .into_js_value()
                .unchecked_into(),
                BindingTarget::Effect,
            );
            JsValue::UNDEFINED
        })
        .into_js_value();
        js_sys::Reflect::set(&props, &"children".into(), &render).unwrap();
        for_each(props.into()).unwrap();
        counts
    }

    #[wasm_bindgen_test]
    fn removed_items_stop_listening_and_run_their_cleanup() {
        for keyed in [true, false] {
            let items = create_signal(js_sys::Array::of2(&keyed_item("a"), &keyed_item("b")).into());
            let shared = create_signal(0.into());
            let counts = counted_list(items, shared, keyed);
            write_signal(items, js_sys::Array::new().into());
            assert_eq!(counts.get(), [2, 2]);
            write_signal(shared, 1.into());
            assert_eq!(counts.get(), [2, 2]);

            let in_use = signals::counts();
            for _ in 0..20 {
                write_signal(items, js_sys::Array::of2(&keyed_item("a"), &keyed_item("b")).into());
                write_signal(items, js_sys::Array::new().into());
            }
            assert_eq!(signals::counts(), in_use);
        }
    }
}
