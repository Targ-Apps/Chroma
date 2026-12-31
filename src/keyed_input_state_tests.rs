use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;

use crate::signals::{create_signal, write_signal};

wasm_bindgen_test_configure!(run_in_browser);

fn item(id: &str) -> JsValue {
    let value = js_sys::Object::new();
    js_sys::Reflect::set(&value, &"id".into(), &JsValue::from_str(id)).unwrap();
    value.into()
}

fn list(ids: &[&str]) -> JsValue {
    let values = js_sys::Array::new();
    for id in ids {
        values.push(&item(id));
    }
    values.into()
}

fn focus(element: &web_sys::Element) {
    js_sys::Reflect::get(element, &"focus".into())
        .unwrap()
        .dyn_into::<js_sys::Function>()
        .unwrap()
        .call0(element)
        .unwrap();
}

fn keyed_for(
    items: crate::graph::SignalId,
    focus_on: Option<(String, web_sys::Element)>,
) -> web_sys::Element {
    let props = js_sys::Object::new();
    let each = Closure::<dyn Fn() -> JsValue>::new(move || crate::signals::read_signal(items))
        .into_js_value()
        .unchecked_into::<js_sys::Function>();
    js_sys::Reflect::set(&props, &"each".into(), &each).unwrap();
    js_sys::Reflect::set(&props, &"key".into(), &JsValue::from_str("id")).unwrap();

    let render: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(move |value| {
        let id = js_sys::Reflect::get(&value, &"id".into())
            .unwrap()
            .as_string()
            .unwrap();
        if let Some((focus_id, target)) = &focus_on
            && focus_id == &id
        {
            focus(target);
        }
        let input = crate::dom::document()
            .unwrap()
            .create_element("input")
            .unwrap();
        input.set_attribute("data-id", &id).unwrap();
        input.into()
    })
    .into_js_value()
    .unchecked_into();
    js_sys::Reflect::set(&props, &"children".into(), &render).unwrap();

    crate::components::for_each(props.into())
        .unwrap()
        .unchecked_into()
}

fn input_for(root: &web_sys::Element, id: &str) -> web_sys::Element {
    let inputs = root.query_selector_all("input").unwrap();
    for index in 0..inputs.length() {
        let input = inputs
            .item(index)
            .unwrap()
            .dyn_into::<web_sys::Element>()
            .unwrap();
        if input.get_attribute("data-id").as_deref() == Some(id) {
            return input;
        }
    }
    panic!("missing input for item {id}");
}

fn assert_input_state(
    root: &web_sys::Element,
    document: &web_sys::Document,
    expected: &web_sys::Element,
) {
    let input = input_for(root, "a");
    assert!(
        input.is_same_node(Some(expected)),
        "keyed input node was recreated"
    );
    assert_eq!(
        js_sys::Reflect::get(&input, &"value".into())
            .unwrap()
            .as_string()
            .as_deref(),
        Some("unsaved draft"),
        "the live input value must stay on the reused node"
    );
    assert!(
        document
            .active_element()
            .is_some_and(|active| active.is_same_node(Some(expected))),
        "the focused keyed input must remain focused"
    );
    assert_eq!(
        js_sys::Reflect::get(&input, &"selectionStart".into())
            .unwrap()
            .as_f64(),
        Some(3.0),
        "the selection start must remain on the reused input"
    );
    assert_eq!(
        js_sys::Reflect::get(&input, &"selectionEnd".into())
            .unwrap()
            .as_f64(),
        Some(8.0),
        "the selection end must remain on the reused input"
    );
    assert_eq!(
        js_sys::Reflect::get(&input, &"selectionDirection".into())
            .unwrap()
            .as_string()
            .as_deref(),
        Some("forward")
    );
}

#[wasm_bindgen_test]
fn for_key_preserves_input_state_and_focus_across_reorder_insert_and_delete() {
    let items = create_signal(list(&["a", "b"]));
    let root = keyed_for(items, None);
    let document = crate::dom::document().unwrap();
    let host = document.document_element().unwrap();
    host.append_child(&root).unwrap();

    let input = input_for(&root, "a");
    js_sys::Reflect::set(&input, &"value".into(), &JsValue::from_str("unsaved draft")).unwrap();
    focus(&input);
    let set_selection = js_sys::Reflect::get(&input, &"setSelectionRange".into())
        .unwrap()
        .dyn_into::<js_sys::Function>()
        .unwrap();
    set_selection
        .call3(
            &input,
            &JsValue::from_f64(3.0),
            &JsValue::from_f64(8.0),
            &JsValue::from_str("forward"),
        )
        .unwrap();
    assert_input_state(&root, &document, &input);

    write_signal(items, list(&["b", "a"]));
    assert_input_state(&root, &document, &input);

    write_signal(items, list(&["c", "b", "a"]));
    assert_input_state(&root, &document, &input);

    write_signal(items, list(&["c", "a"]));
    assert_input_state(&root, &document, &input);

    write_signal(items, list(&["c"]));
    assert!(
        !js_sys::Reflect::get(&input, &"isConnected".into())
            .unwrap()
            .as_bool()
            .unwrap_or(false),
        "a removed focused input must not be reconnected"
    );
    assert!(
        !document
            .active_element()
            .is_some_and(|active| active.is_same_node(Some(&input))),
        "a removed item must not steal focus back"
    );

    let outside = document.create_element("input").unwrap();
    host.append_child(&outside).unwrap();
    focus(&outside);
    write_signal(items, list(&["c", "b"]));
    assert!(
        document
            .active_element()
            .is_some_and(|active| active.is_same_node(Some(&outside))),
        "a keyed update must not alter focus outside its slot"
    );

    host.remove_child(&root).unwrap();
    host.remove_child(&outside).unwrap();
}

#[wasm_bindgen_test]
fn for_key_does_not_override_a_new_focus_during_render() {
    let items = create_signal(list(&["a"]));
    let document = crate::dom::document().unwrap();
    let host = document.document_element().unwrap();
    let outside = document.create_element("input").unwrap();
    host.append_child(&outside).unwrap();
    let root = keyed_for(items, Some(("b".to_string(), outside.clone())));
    host.append_child(&root).unwrap();

    let previous = input_for(&root, "a");
    focus(&previous);
    write_signal(items, list(&["b", "a"]));
    assert!(
        document
            .active_element()
            .is_some_and(|active| active.is_same_node(Some(&outside))),
        "the explicit new focus must take precedence over restoration"
    );

    host.remove_child(&root).unwrap();
    host.remove_child(&outside).unwrap();
}
