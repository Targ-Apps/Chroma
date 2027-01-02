//! DOM node creation and reactive binding mounting via web-sys.

use std::borrow::Cow;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::signals::{BindingTarget, create_binding};

// The same DOM calls web-sys has, taking JS strings as they are: text that
// came from JS would otherwise be decoded to Rust and encoded back.
#[wasm_bindgen]
extern "C" {
    type Dom;

    #[wasm_bindgen(method, catch, js_name = setAttribute)]
    fn set_attribute(this: &Dom, name: &JsValue, value: &JsValue) -> Result<(), JsValue>;

    #[wasm_bindgen(method, js_name = removeAttribute)]
    fn remove_attribute(this: &Dom, name: &JsValue);

    #[wasm_bindgen(method, js_name = createTextNode)]
    fn create_text_node(this: &Dom, text: &JsValue) -> web_sys::Text;

    #[wasm_bindgen(method, setter, js_name = textContent)]
    fn set_text_content(this: &Dom, text: &JsValue);
}

thread_local! {
    static DOCUMENT: Option<web_sys::Document> = web_sys::window().and_then(|w| w.document());
    /// Copied for every slot: one call instead of two.
    static SLOT: Option<web_sys::Element> = DOCUMENT.with(|doc| {
        let slot = doc.as_ref()?.create_element("span").ok()?;
        slot.set_attribute("style", "display: contents").ok()?;
        Some(slot)
    });
}

pub fn document() -> Result<web_sys::Document, JsValue> {
    DOCUMENT
        .with(Clone::clone)
        .ok_or_else(|| JsValue::from_str("chroma: no document available (are you running in a browser?)"))
}

/// A `<span>` that takes no part in the layout, to hold content that changes.
pub fn create_slot() -> Result<web_sys::Element, JsValue> {
    SLOT.with(|slot| match slot {
        Some(slot) => slot.clone_node().map(JsCast::unchecked_into),
        None => Err(JsValue::from_str("chroma: no document available (are you running in a browser?)")),
    })
}

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Tags that only exist in SVG: created as HTML they would never be painted.
/// The ones both languages have (`a`, `title`, `style`, `script`) stay HTML.
fn is_svg_tag(tag: &str) -> bool {
    tag.starts_with("fe")
        || matches!(
            tag,
            "svg" | "g" | "path" | "circle" | "rect" | "line" | "polyline" | "polygon" | "ellipse"
                | "text" | "tspan" | "textPath" | "defs" | "use" | "symbol" | "marker" | "mask"
                | "clipPath" | "pattern" | "linearGradient" | "radialGradient" | "stop" | "filter"
                | "image" | "foreignObject" | "animate" | "animateTransform" | "animateMotion" | "set"
        )
}

/// What holds the changing content of a parent: an HTML `<span>` inside an SVG would not be painted.
fn slot_for(parent_tag: &str) -> Result<web_sys::Element, JsValue> {
    let tag = match parent_tag {
        "text" | "tspan" | "textPath" => "tspan",
        "foreignObject" => return create_slot(),
        tag if is_svg_tag(tag) => "g",
        _ => return create_slot(),
    };
    document()?.create_element_ns(Some(SVG_NAMESPACE), tag)
}

/// Creates an HTML or SVG element with its props and children.
pub fn create_element(
    tag: &str,
    props: &JsValue,
    children: &js_sys::Array,
) -> Result<web_sys::Element, JsValue> {
    let doc = document()?;
    let element = if is_svg_tag(tag) {
        doc.create_element_ns(Some(SVG_NAMESPACE), tag)?
    } else {
        doc.create_element(tag)?
    };

    if props.is_object() {
        for name in js_sys::Object::keys(props.unchecked_ref::<js_sys::Object>()).iter() {
            let value = js_sys::Reflect::get(props, &name)?;
            apply_prop(&element, &name, &value)?;
        }
    }

    for child in children.iter() {
        append_child(&doc, &element, &child, tag)?;
    }

    Ok(element)
}

/// Creates a DocumentFragment with the given children.
pub fn create_fragment(children: &js_sys::Array) -> Result<web_sys::DocumentFragment, JsValue> {
    let doc = document()?;
    let fragment = doc.create_document_fragment();
    for child in children.iter() {
        append_child_value(&doc, &fragment, &child)?;
    }
    Ok(fragment)
}

fn apply_prop(element: &web_sys::Element, name: &JsValue, value: &JsValue) -> Result<(), JsValue> {
    let key = name.as_string().unwrap_or_default();
    // ref: delivers the freshly created node (useRef object or callback).
    if key == "ref" {
        if let Some(callback) = value.dyn_ref::<js_sys::Function>() {
            callback.call1(&JsValue::NULL, element)?;
        } else if value.is_object() {
            js_sys::Reflect::set(value, &"current".into(), element)?;
        }
        return Ok(());
    }

    if value.is_function() {
        // Events: onClick, onInput, ... → listener for "click", "input", ...
        if let Some(event) = key.strip_prefix("on")
            && !event.is_empty()
        {
            let listener: &js_sys::Function = value.unchecked_ref();
            element.add_event_listener_with_callback(dom_event_name(event).as_ref(), listener)?;
            return Ok(());
        }
        // Any other function prop → reactive attribute.
        create_binding(
            value.clone().unchecked_into(),
            BindingTarget::Attribute {
                element: element.clone(),
                name: attribute_name(&key, name),
            },
        );
        return Ok(());
    }

    // Static attribute; false/null/undefined mean "no attribute".
    if value.is_null() || value.is_undefined() || *value == JsValue::FALSE {
        return Ok(());
    }
    element.unchecked_ref::<Dom>().set_attribute(&attribute_name(&key, name), &display_value(value))
}

/// DOM attribute for a prop: the name itself, or the one React-style names stand for.
fn attribute_name(key: &str, name: &JsValue) -> JsValue {
    match key {
        "className" => "class".into(),
        "htmlFor" => "for".into(),
        _ => name.clone(),
    }
}

/// Dynamic attribute semantics: false/null/undefined remove it.
pub fn set_dynamic_attribute(element: &web_sys::Element, name: &JsValue, value: &JsValue) {
    let element: &Dom = element.unchecked_ref();
    if value.is_null() || value.is_undefined() || *value == JsValue::FALSE {
        element.remove_attribute(name);
    } else if element.set_attribute(name, &display_value(value)).is_err() {
        let name = name.as_string().unwrap_or_default();
        crate::trace::log_error(&format!("chroma: failed to set attribute '{name}'"));
    }
}

/// What the DOM shows for a value: nothing for null/undefined and JSON for an
/// object. The DOM itself turns the rest into text, just like `String(value)`.
fn display_value(value: &JsValue) -> JsValue {
    if value.is_null() || value.is_undefined() {
        JsValue::from_str("")
    } else if value.is_object() {
        js_sys::JSON::stringify(value).map(JsValue::from).unwrap_or_else(|_| JsValue::from_str(""))
    } else {
        value.clone()
    }
}

/// `onClick` → `click`; avoids allocating when the suffix is already lowercase.
fn dom_event_name(event: &str) -> Cow<'_, str> {
    if event.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(event.to_ascii_lowercase())
    } else {
        Cow::Borrowed(event)
    }
}

/// Removes all children from a container node.
pub fn clear_children(parent: &web_sys::Node) {
    parent.unchecked_ref::<Dom>().set_text_content(&JsValue::from_str(""));
}

/// Replaces the content of a dynamic slot with the evaluated value, unless
/// mounting it made `is_current` false.
pub fn replace_slot_content(slot: &web_sys::Element, value: &JsValue, is_current: impl Fn() -> bool) {
    // A text over whatever was there, the usual update, is a single call.
    if value.is_string() || value.as_f64().is_some() {
        slot.unchecked_ref::<Dom>().set_text_content(&display_value(value));
        return;
    }
    if let Some(node) = value.dyn_ref::<web_sys::Node>() {
        clear_children(slot);
        slot.append_child(node).ok();
        return;
    }
    let Ok(doc) = document() else {
        return;
    };
    // Mounted aside first: the page changes once, and not at all if this is no longer what it should show.
    let content = doc.create_document_fragment();
    // (the tag name of an HTML element is in capitals: it never looks like one of SVG)
    append_child(&doc, &content, value, &slot.tag_name()).ok();
    if is_current() {
        clear_children(slot);
        slot.append_child(&content).ok();
    }
}

/// Appends an arbitrary value as a child: nodes, text, reactive
/// functions or arrays (flattened recursively).
pub fn append_child_value(
    doc: &web_sys::Document,
    parent: &web_sys::Node,
    child: &JsValue,
) -> Result<(), JsValue> {
    append_child(doc, parent, child, "")
}

/// `parent_tag` is the tag the child ends up in, which decides what its slots are made of.
fn append_child(
    doc: &web_sys::Document,
    parent: &web_sys::Node,
    child: &JsValue,
    parent_tag: &str,
) -> Result<(), JsValue> {
    if child.is_string() {
        parent.append_child(&doc.unchecked_ref::<Dom>().create_text_node(child))?;
        return Ok(());
    }

    // null/undefined/booleans render nothing.
    if child.is_null() || child.is_undefined() || child.as_bool().is_some() {
        return Ok(());
    }

    if let Some(node) = child.dyn_ref::<web_sys::Node>() {
        parent.append_child(node)?;
        return Ok(());
    }

    if child.is_function() {
        // Reactive child: slot with a binding that accepts DOM nodes or text.
        let slot = slot_for(parent_tag)?;
        parent.append_child(&slot)?;
        create_binding(
            child.clone().unchecked_into(),
            BindingTarget::DynamicChild { slot },
        );
        return Ok(());
    }

    if js_sys::Array::is_array(child) {
        let items: &js_sys::Array = child.unchecked_ref();
        for item in items.iter() {
            append_child(doc, parent, &item, parent_tag)?;
        }
        return Ok(());
    }

    parent.append_child(&doc.unchecked_ref::<Dom>().create_text_node(&display_value(child)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{create_signal, read_signal, write_signal};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    #[wasm_bindgen_test]
    fn create_element_sets_static_attributes_with_name_aliases() {
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"className".into(), &"card".into()).unwrap();
        js_sys::Reflect::set(&props, &"htmlFor".into(), &"input-id".into()).unwrap();
        js_sys::Reflect::set(&props, &"title".into(), &"hi".into()).unwrap();

        let el = create_element("label", &props.into(), &js_sys::Array::new()).unwrap();

        assert_eq!(el.get_attribute("class").as_deref(), Some("card"));
        assert_eq!(el.get_attribute("for").as_deref(), Some("input-id"));
        assert_eq!(el.get_attribute("title").as_deref(), Some("hi"));
    }

    #[wasm_bindgen_test]
    fn create_element_omits_falsy_attributes() {
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"hidden".into(), &JsValue::FALSE).unwrap();
        js_sys::Reflect::set(&props, &"data-x".into(), &JsValue::NULL).unwrap();

        let el = create_element("div", &props.into(), &js_sys::Array::new()).unwrap();

        assert!(!el.has_attribute("hidden"));
        assert!(!el.has_attribute("data-x"));
    }

    #[wasm_bindgen_test]
    fn create_element_wires_on_prefixed_function_props_as_event_listeners() {
        let clicks = Rc::new(Cell::new(0));
        let c = clicks.clone();
        let on_click: js_sys::Function = Closure::<dyn Fn()>::new(move || c.set(c.get() + 1))
            .into_js_value()
            .unchecked_into();

        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"onClick".into(), &on_click).unwrap();
        let el = create_element("button", &props.into(), &js_sys::Array::new()).unwrap();

        el.dispatch_event(&web_sys::Event::new("click").unwrap())
            .unwrap();
        assert_eq!(clicks.get(), 1);
    }

    #[wasm_bindgen_test]
    fn create_element_ref_prop_sets_current_on_an_object_ref() {
        let ref_obj = js_sys::Object::new();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"ref".into(), &ref_obj).unwrap();

        let el = create_element("div", &props.into(), &js_sys::Array::new()).unwrap();

        let current = js_sys::Reflect::get(&ref_obj, &"current".into()).unwrap();
        let current_el = current
            .dyn_ref::<web_sys::Element>()
            .expect("current should hold the created element");
        assert_eq!(current_el, &el);
    }

    #[wasm_bindgen_test]
    fn create_element_ref_prop_invokes_a_callback_ref() {
        let received: Rc<RefCell<Option<web_sys::Element>>> = Rc::new(RefCell::new(None));
        let r = received.clone();
        let ref_cb: js_sys::Function = Closure::<dyn Fn(web_sys::Element)>::new(move |el| {
            *r.borrow_mut() = Some(el);
        })
        .into_js_value()
        .unchecked_into();

        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"ref".into(), &ref_cb).unwrap();
        let el = create_element("div", &props.into(), &js_sys::Array::new()).unwrap();

        assert_eq!(received.borrow().as_ref(), Some(&el));
    }

    #[wasm_bindgen_test]
    fn create_element_function_prop_becomes_a_reactive_attribute() {
        let id = create_signal(JsValue::from_str("light"));
        let getter: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || read_signal(id))
            .into_js_value()
            .unchecked_into();

        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"class".into(), &getter).unwrap();
        let el = create_element("main", &props.into(), &js_sys::Array::new()).unwrap();

        assert_eq!(el.get_attribute("class").as_deref(), Some("light"));
        write_signal(id, JsValue::from_str("dark"));
        assert_eq!(el.get_attribute("class").as_deref(), Some("dark"));
    }

    #[wasm_bindgen_test]
    fn append_child_value_renders_text_and_skips_null_and_booleans() {
        let doc = document().unwrap();
        let parent = doc.create_element("div").unwrap();

        append_child_value(&doc, &parent, &JsValue::from_f64(3.0)).unwrap();
        append_child_value(&doc, &parent, &JsValue::NULL).unwrap();
        append_child_value(&doc, &parent, &JsValue::from_bool(true)).unwrap();

        assert_eq!(parent.child_nodes().length(), 1);
        assert_eq!(parent.text_content().as_deref(), Some("3"));
    }

    #[wasm_bindgen_test]
    fn append_child_value_flattens_nested_arrays_recursively() {
        let doc = document().unwrap();
        let parent = doc.create_element("ul").unwrap();

        let inner = js_sys::Array::of2(&"a".into(), &"b".into());
        let outer = js_sys::Array::of2(&"x".into(), &inner);

        append_child_value(&doc, &parent, &outer.into()).unwrap();

        assert_eq!(parent.child_nodes().length(), 3);
        assert_eq!(parent.text_content().as_deref(), Some("xab"));
    }

    #[wasm_bindgen_test]
    fn append_child_value_mounts_a_reactive_slot_that_updates_on_write() {
        let id = create_signal(JsValue::from_f64(1.0));
        let doc = document().unwrap();
        let parent = doc.create_element("p").unwrap();

        let getter: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || read_signal(id))
            .into_js_value()
            .unchecked_into();
        append_child_value(&doc, &parent, &getter.into()).unwrap();

        assert_eq!(parent.text_content().as_deref(), Some("1"));
        write_signal(id, JsValue::from_f64(2.0));
        assert_eq!(parent.text_content().as_deref(), Some("2"));
    }

    #[wasm_bindgen_test]
    fn svg_tags_and_their_changing_content_are_created_as_svg() {
        let shown = create_signal(JsValue::from_f64(4.0));
        let radius: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || read_signal(shown))
            .into_js_value()
            .unchecked_into();
        let content: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            let circle = create_element("circle", &JsValue::UNDEFINED, &js_sys::Array::new()).unwrap();
            read_signal(shown);
            js_sys::Array::of1(&circle).into()
        })
        .into_js_value()
        .unchecked_into();
        let props = js_sys::Object::new();
        js_sys::Reflect::set(&props, &"viewBox".into(), &"0 0 8 8".into()).unwrap();
        let label = create_element("text", &JsValue::UNDEFINED, &js_sys::Array::of1(&radius)).unwrap();
        let svg = create_element("svg", &props.into(), &js_sys::Array::of2(&content, &label)).unwrap();

        assert_eq!(svg.outer_html(), "<svg viewBox=\"0 0 8 8\"><g><circle></circle></g><text><tspan>4</tspan></text></svg>");
        for tag in ["g", "circle", "tspan"] {
            let node = svg.query_selector(tag).unwrap().unwrap();
            assert_eq!(node.namespace_uri().as_deref(), Some(SVG_NAMESPACE), "{tag}");
        }
        write_signal(shown, JsValue::from_f64(5.0));
        assert_eq!(label.text_content().as_deref(), Some("5"));

        let inside = create_element("foreignObject", &JsValue::UNDEFINED, &js_sys::Array::of1(&create_slot().unwrap())).unwrap();
        assert_eq!(inside.first_element_child().unwrap().tag_name(), "SPAN");
    }

    #[wasm_bindgen_test]
    fn a_slot_goes_from_text_to_nodes_to_nothing_and_back() {
        let id = create_signal("text".into());
        let doc = document().unwrap();
        let parent = doc.create_element("p").unwrap();
        let getter: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || read_signal(id))
            .into_js_value()
            .unchecked_into();
        append_child_value(&doc, &parent, &getter.into()).unwrap();

        let node = doc.create_element("b").unwrap();
        node.set_text_content(Some("node"));
        let list = js_sys::Array::of2(&"one ".into(), &doc.create_element("i").unwrap());
        for (value, html) in [
            (node.into(), "<b>node</b>"),
            (list.into(), "one <i></i>"),
            (JsValue::NULL, ""),
            ("".into(), ""),
            (JsValue::from_f64(2.0), "2"),
        ] {
            write_signal(id, value);
            assert_eq!(parent.first_element_child().unwrap().inner_html(), html);
        }
    }

    #[wasm_bindgen_test]
    fn values_are_shown_the_way_javascript_writes_them() {
        let doc = document().unwrap();
        let object = js_sys::Object::new();
        js_sys::Reflect::set(&object, &"a".into(), &1.into()).unwrap();
        for (value, text) in [
            (JsValue::from_f64(3.5), "3.5"),
            (JsValue::from_f64(-0.0), "0"),
            (JsValue::from_f64(1e21), "1e+21"),
            (JsValue::from_f64(f64::INFINITY), "Infinity"),
            (object.into(), r#"{"a":1}"#),
            (JsValue::NULL, ""),
            (JsValue::TRUE, ""),
        ] {
            let parent = doc.create_element("p").unwrap();
            append_child_value(&doc, &parent, &value).unwrap();
            assert_eq!(parent.text_content().unwrap(), text);
        }
        let input = doc.create_element("input").unwrap();
        for (value, shown) in [(JsValue::TRUE, Some("true")), (JsValue::from_f64(2.0), Some("2")), (JsValue::FALSE, None)] {
            set_dynamic_attribute(&input, &"disabled".into(), &value);
            assert_eq!(input.get_attribute("disabled").as_deref(), shown);
        }
    }
}
