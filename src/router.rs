//! Client-side router: URL-style routes with reserved verb handlers
//! (`GET`/`POST`/`PUT`/`DELETE`/`CUSTOM`), reactive navigation and a
//! generic request dispatcher.
//!
//! Chroma ships no bundler and no server-side rendering, so there is no
//! file-system scan like Next.js' `app/` directory: the app builds its own
//! route table (typically one entry per file, by convention) and hands it
//! to [`createRouter`]. Each entry looks like a Next.js route module:
//!
//! ```js
//! const routes = [
//!     {
//!         path: "/",
//!         component: () => e(Library, {}),
//!     },
//!     {
//!         path: "/apps/:id",
//!         component: (props) => e(AppView, { id: props.params.id }),
//!         GET(req) { return loadApp(req.params.id); },
//!         DELETE(req) { return removeApp(req.params.id); },
//!         CUSTOM(op, req) {
//!             if (op === "reload") return reloadApp(req.params.id);
//!             throw new Error(`unknown op: ${op}`);
//!         },
//!     },
//! ];
//!
//! const router = createRouter(routes, { mode: "hash" });
//! router.navigate("/apps/42");
//! await router.request({ method: "DELETE", path: "/apps/42" });
//! ```
//!
//! `GET`, `POST`, `PUT` and `DELETE` are reserved verb names; anything else
//! a route needs to expose (an app-specific action, a webhook-like
//! notification, ...) goes through `CUSTOM(op, request)`, where `op` is the
//! only free-form part of the contract. This mirrors how the desktop
//! shell's `postMessage` bridge already tags each call with an `op` string
//! (see Chroma-Desktop's `chroma-fs` channel) — `request()` gives that
//! pattern one router instead of a hand-rolled `switch`.
//!
//! Two independent concerns share the same route table:
//! - **Navigation** (`navigate`, `back`, `current`, `View`): which page is
//!   showing, driven by a signal so [`crate::components`]-style reactive
//!   re-rendering falls out for free.
//! - **Requests** (`request`): a synchronous-or-async call into a route's
//!   verb handler, independent of what is currently on screen — the shape
//!   a webhook or an RPC bridge needs.
//!
//! Default navigation mode is `"hash"` (`#/path?query`), not `"history"`:
//! Chroma's local dev/app servers (see `docs/architecture.mdx`) only serve
//! static files by exact path with no SPA fallback, so a `pushState`d path
//! would 404 on refresh. `"history"` mode is opt-in for hosts that do
//! rewrite unknown paths to `index.html`. The opt-in `"pages"` mode uses
//! document navigation and expects a generated HTML file for every declared
//! route. A dynamic route lists its generated URLs in `paths`:
//!
//! ```js
//! const router = createRouter([
//!   { path: "/", component: Home },
//!   { path: "/blog/:slug", paths: ["/blog/hello"], component: Post },
//! ], { mode: "pages" });
//! router.navigate("/blog/hello?from=home#comments");
//! ```
//!
//! For `routing.mode: "pages"`, `/a/b` maps to `a/b/index.html`. The
//! router returns the decoded query in `query` and the URL fragment, including
//! its leading `#`, in `hash`. Normal anchors keep their browser behavior.

use std::collections::HashMap;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::signals::{self, BindingTarget};

// --- Route pattern matching (pure — no JsValue, testable with `cargo test`) --

#[cfg(any(test, not(feature = "perf-route-stream")))]
#[derive(Debug, PartialEq, Eq, Clone)]
enum Segment {
    Static(String),
    Param(String),
    /// `*rest` — swallows every remaining segment (must be last).
    Wildcard(String),
}

#[cfg(any(test, not(feature = "perf-route-stream")))]
fn parse_pattern(pattern: &str) -> Vec<Segment> {
    pattern
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            if let Some(name) = s.strip_prefix(':') {
                Segment::Param(name.to_owned())
            } else if let Some(name) = s.strip_prefix('*') {
                Segment::Wildcard(if name.is_empty() { "wildcard".to_owned() } else { name.to_owned() })
            } else {
                Segment::Static(s.to_owned())
            }
        })
        .collect()
}

#[cfg(any(test, not(feature = "perf-route-stream")))]
fn split_path_segments(path: &str) -> Vec<&str> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect()
}

#[cfg(any(test, not(feature = "perf-route-stream")))]
/// Matches `path` against a route `pattern` (`/apps/:id`, `/files/*rest`),
/// returning the extracted params or `None` when it does not match. Any
/// query string or hash on `path` is ignored.
fn match_path_base(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    let segments = parse_pattern(pattern);
    let parts = split_path_segments(path);

    let mut params = HashMap::new();
    let mut i = 0;
    for segment in &segments {
        match segment {
            Segment::Wildcard(name) => {
                params.insert(name.clone(), parts.get(i..).unwrap_or(&[]).join("/"));
                return Some(params);
            }
            Segment::Param(name) => {
                let value = *parts.get(i)?;
                params.insert(name.clone(), value.to_owned());
                i += 1;
            }
            Segment::Static(expected) => {
                if parts.get(i).copied() != Some(expected.as_str()) {
                    return None;
                }
                i += 1;
            }
        }
    }
    if i == parts.len() { Some(params) } else { None }
}

#[cfg(any(test, feature = "perf-route-stream"))]
fn match_path_stream(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.trim_matches('/').split('/').filter(|s| !s.is_empty());
    let mut params = HashMap::new();
    for segment in pattern.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
        if let Some(name) = segment.strip_prefix('*') {
            let name = if name.is_empty() { "wildcard" } else { name };
            params.insert(name.to_owned(), parts.collect::<Vec<_>>().join("/"));
            return Some(params);
        } else if let Some(name) = segment.strip_prefix(':') {
            params.insert(name.to_owned(), parts.next()?.to_owned());
        } else if parts.next() != Some(segment) {
            return None;
        }
    }
    if parts.next().is_none() { Some(params) } else { None }
}

fn match_path(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    #[cfg(feature = "perf-route-stream")]
    { match_path_stream(pattern, path) }
    #[cfg(not(feature = "perf-route-stream"))]
    { match_path_base(pattern, path) }
}
/// Percent-decodes a `application/x-www-form-urlencoded` component. Works
/// on raw bytes (never slices a `&str`) so malformed input cannot panic on
/// a char-boundary.
fn decode_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() && bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit() => {
                let hi = (bytes[i + 1] as char).to_digit(16).unwrap() as u8;
                let lo = (bytes[i + 2] as char).to_digit(16).unwrap() as u8;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses a query string (`"a=1&b=2"` or `"?a=1&b=2"`) into a flat map.
fn parse_query(input: &str) -> HashMap<String, String> {
    let query = input.strip_prefix('?').unwrap_or(input);
    let mut out = HashMap::new();
    if query.is_empty() {
        return out;
    }
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let key = decode_component(parts.next().unwrap_or(""));
        let value = decode_component(parts.next().unwrap_or(""));
        out.insert(key, value);
    }
    out
}

fn split_location(location: &str) -> (&str, &str) {
    match location.split_once('?') {
        Some((path, search)) => (path, search),
        None => (location, ""),
    }
}

fn split_page_location(location: &str) -> (&str, &str, &str) {
    let (base, hash) = location.split_at(location.find('#').unwrap_or(location.len()));
    let (path, query) = split_location(base);
    (path, query, hash)
}

/// The reserved verbs a route may implement. `Custom` covers everything
/// else, dispatched with an explicit `op` tag so a single route can expose
/// many named actions (webhook-style notifications, app-specific commands)
/// without inventing new reserved words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Get,
    Post,
    Put,
    Delete,
    Custom,
}

impl Method {
    fn parse(raw: &str) -> Method {
        match raw.to_ascii_uppercase().as_str() {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "DELETE" => Method::Delete,
            _ => Method::Custom,
        }
    }

    fn handler_key(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
            Method::Custom => "CUSTOM",
        }
    }
}

// --- JS interop helpers ------------------------------------------------------

fn get(obj: &js_sys::Object, key: &str) -> JsValue {
    js_sys::Reflect::get(obj, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

fn set_fn(obj: &js_sys::Object, key: &str, value: js_sys::Function) -> Result<(), JsValue> {
    js_sys::Reflect::set(obj, &JsValue::from_str(key), &value).map(|_| ())
}

fn map_to_object(map: &HashMap<String, String>) -> js_sys::Object {
    let obj = js_sys::Object::new();
    for (key, value) in map {
        js_sys::Reflect::set(&obj, &JsValue::from_str(key), &JsValue::from_str(value)).ok();
    }
    obj
}

/// `matchRoute(pattern, path)` → `{ ...params } | null`. Exposed standalone
/// so an app can build its own matching logic on top of the same rules
/// `createRouter` uses internally.
#[wasm_bindgen(js_name = matchRoute)]
pub fn match_route_js(pattern: String, path: String) -> JsValue {
    match match_path(&pattern, &path) {
        Some(params) => map_to_object(&params).into(),
        None => JsValue::NULL,
    }
}

/// `parseQuery("?a=1&b=2")` → `{ a: "1", b: "2" }`.
#[wasm_bindgen(js_name = parseQuery)]
pub fn parse_query_js(input: String) -> JsValue {
    map_to_object(&parse_query(&input)).into()
}

// --- Browser location ---------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoutingMode {
    Hash,
    History,
    Pages,
}

fn current_location(mode: RoutingMode) -> String {
    let Some(window) = web_sys::window() else {
        return String::new();
    };
    let location = window.location();
    if mode == RoutingMode::Hash {
        let hash = location.hash().unwrap_or_default();
        return hash.strip_prefix('#').unwrap_or(&hash).to_owned();
    }

    let mut path = location.pathname().unwrap_or_default();
    path.push_str(&location.search().unwrap_or_default());
    if mode == RoutingMode::Pages {
        path.push_str(&location.hash().unwrap_or_default());
    }
    path
}

fn navigate_to(mode: RoutingMode, path: &str, replace: bool) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let location = window.location();
    match mode {
        RoutingMode::Pages => {
            // Assigning just a new fragment would keep the old document alive.
            // A normal <a href="#..."> retains native fragment scrolling.
            let fragment_only = path
                .split_once('#')
                .is_some_and(|(base, _)| base == current_location(RoutingMode::History));
            let result = if replace {
                location.replace(path)
            } else {
                location.assign(path)
            };
            if result.is_ok() && fragment_only {
                location.reload().ok();
            }
        }
        RoutingMode::History => {
            let Ok(history) = window.history() else {
                return;
            };
            if replace {
                history
                    .replace_state_with_url(&JsValue::NULL, "", Some(path))
                    .ok();
            } else {
                history
                    .push_state_with_url(&JsValue::NULL, "", Some(path))
                    .ok();
            }
        }
        RoutingMode::Hash => {
            if replace {
                location.replace(&format!("#{path}")).ok();
            } else {
                location.set_hash(path).ok();
            }
        }
    }
}

/// Reject destinations that a browser could resolve to another origin or
/// normalize to a different page. Query and fragment never select a file.
fn safe_pages_location(location: &str) -> bool {
    if location.bytes().any(|b| b.is_ascii_control()) {
        return false;
    }
    let (path, _, _) = split_page_location(location);
    if path == "/" {
        return true;
    }
    let Some(tail) = path.strip_prefix('/') else {
        return false;
    };
    tail.split('/').all(|segment| {
        // Only canonical URL paths are declared. Check escapes before decoding
        // so a truncated or malformed escape cannot pass the file-name check.
        if segment.is_empty()
            || segment.split('%').skip(1).any(|suffix| {
                !suffix
                    .as_bytes()
                    .get(..2)
                    .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            })
        {
            return false;
        }
        let decoded = decode_component(segment);
        !matches!(decoded.as_str(), "." | "..")
            && !decoded.contains(['/', '\\'])
            && !decoded.bytes().any(|b| b.is_ascii_control())
    })
}

/// Returns the first matching route. Pages mode limits dynamic routes to
/// concrete destinations in their `paths` list and includes the URL hash.
fn build_match_result(routes: &js_sys::Array, location: &str, mode: RoutingMode) -> JsValue {
    let (path, search, hash) = if mode == RoutingMode::Pages {
        if !safe_pages_location(location) {
            return JsValue::NULL;
        }
        split_page_location(location)
    } else {
        let (path, search) = split_location(location);
        (path, search, "")
    };
    for route in routes.iter() {
        let Some(route_obj) = route.dyn_ref::<js_sys::Object>() else {
            continue;
        };
        let Some(pattern) = get(route_obj, "path").as_string() else {
            continue;
        };
        let Some(params) = match_path(&pattern, path) else {
            continue;
        };

        // Named parameters and wildcards only exist for generated documents.
        if mode == RoutingMode::Pages && !params.is_empty() {
            let paths = get(route_obj, "paths");
            let Some(paths) = paths.dyn_ref::<js_sys::Array>() else {
                continue;
            };
            if !paths.includes(&JsValue::from_str(path), 0) {
                continue;
            }
        }

        let result = js_sys::Object::new();
        js_sys::Reflect::set(&result, &"route".into(), &route).ok();
        js_sys::Reflect::set(&result, &"path".into(), &JsValue::from_str(path)).ok();
        js_sys::Reflect::set(&result, &"params".into(), &map_to_object(&params)).ok();
        js_sys::Reflect::set(&result, &"query".into(), &map_to_object(&parse_query(search))).ok();
        if mode == RoutingMode::Pages {
            js_sys::Reflect::set(&result, &"hash".into(), &JsValue::from_str(hash)).ok();
        }
        return result.into();
    }
    JsValue::NULL
}

// --- Matching against a live route table -------------------------------------

fn render_matched_view(
    doc: &web_sys::Document,
    slot: &web_sys::Element,
    routes: &js_sys::Array,
    location: &str,
    mode: RoutingMode,
) {
    crate::dom::clear_children(slot);

    let matched = build_match_result(routes, location, mode);
    let Some(matched_obj) = matched.dyn_ref::<js_sys::Object>() else {
        return;
    };
    let route = get(matched_obj, "route");
    let Some(route_obj) = route.dyn_ref::<js_sys::Object>() else {
        return;
    };
    let Some(component) = get(route_obj, "component").dyn_ref::<js_sys::Function>().cloned() else {
        crate::trace::log_error("chroma: matched route has no `component`");
        return;
    };

    let props = js_sys::Object::new();
    js_sys::Reflect::set(&props, &"params".into(), &get(matched_obj, "params")).ok();
    js_sys::Reflect::set(&props, &"query".into(), &get(matched_obj, "query")).ok();
    js_sys::Reflect::set(&props, &"path".into(), &get(matched_obj, "path")).ok();
    if mode == RoutingMode::Pages {
        js_sys::Reflect::set(&props, &"hash".into(), &get(matched_obj, "hash")).ok();
    }

    let _frame = crate::trace::push(crate::trace::function_name(&component));
    match component.call1(&JsValue::NULL, &props.into()) {
        Ok(node) => {
            crate::dom::append_child_value(doc, slot, &node).ok();
        }
        Err(err) => {
            crate::trace::log_error_with("chroma: error rendering the matched route:", &err);
        }
    }
}

// --- Verb dispatch (webhook-style requests, independent of navigation) ------

fn status_result(status: u16, message: &str) -> JsValue {
    let obj = js_sys::Object::new();
    js_sys::Reflect::set(&obj, &"ok".into(), &JsValue::FALSE).ok();
    js_sys::Reflect::set(&obj, &"status".into(), &JsValue::from_f64(status as f64)).ok();
    js_sys::Reflect::set(&obj, &"error".into(), &JsValue::from_str(message)).ok();
    obj.into()
}

/// Routes `request` to the matching route's handler for `request.method`.
///
/// - `GET`/`POST`/`PUT`/`DELETE` call `route.METHOD(normalizedRequest)`.
/// - Anything else is treated as `CUSTOM` and calls
///   `route.CUSTOM(request.op, normalizedRequest)`.
/// - No matching route → `{ ok: false, status: 404 }`.
/// - A matching route without that verb → `{ ok: false, status: 405 }`.
///
/// The handler's return value (including a `Promise`, for an async
/// handler) is passed straight back to the caller — `request()` does not
/// itself return a `Promise` unless the handler does.
fn dispatch(routes: &js_sys::Array, request: JsValue) -> JsValue {
    let req_obj = request.dyn_ref::<js_sys::Object>();
    let method_raw = req_obj.and_then(|o| get(o, "method").as_string()).unwrap_or_else(|| "GET".to_owned());
    let path = req_obj.and_then(|o| get(o, "path").as_string()).unwrap_or_default();
    let method = Method::parse(&method_raw);

    for route in routes.iter() {
        let Some(route_obj) = route.dyn_ref::<js_sys::Object>() else {
            continue;
        };
        let Some(pattern) = get(route_obj, "path").as_string() else {
            continue;
        };
        let Some(params) = match_path(&pattern, &path) else {
            continue;
        };

        let handler = get(route_obj, method.handler_key());
        let Some(handler_fn) = handler.dyn_ref::<js_sys::Function>() else {
            return status_result(405, "Method Not Allowed");
        };

        let normalized = js_sys::Object::new();
        js_sys::Reflect::set(&normalized, &"method".into(), &JsValue::from_str(&method_raw)).ok();
        js_sys::Reflect::set(&normalized, &"path".into(), &JsValue::from_str(&path)).ok();
        js_sys::Reflect::set(&normalized, &"params".into(), &map_to_object(&params)).ok();
        let query = req_obj.map(|o| get(o, "query")).unwrap_or(JsValue::UNDEFINED);
        js_sys::Reflect::set(&normalized, &"query".into(), &query).ok();
        let body = req_obj.map(|o| get(o, "body")).unwrap_or(JsValue::UNDEFINED);
        js_sys::Reflect::set(&normalized, &"body".into(), &body).ok();

        // `op` travels on every verb, not just CUSTOM: a route may reuse
        // one sub-operation tag across GET/POST/PUT (e.g. Chroma-Desktop's
        // Chroma-Fs bridge, where `op` picks the exact call within a verb).
        let op = req_obj.and_then(|o| get(o, "op").as_string()).unwrap_or_default();
        js_sys::Reflect::set(&normalized, &"op".into(), &JsValue::from_str(&op)).ok();

        return if method == Method::Custom {
            handler_fn
                .call2(&JsValue::NULL, &JsValue::from_str(&op), &normalized)
                .unwrap_or(JsValue::UNDEFINED)
        } else {
            handler_fn.call1(&JsValue::NULL, &normalized).unwrap_or(JsValue::UNDEFINED)
        };
    }

    status_result(404, "Not Found")
}

// --- createRouter -------------------------------------------------------------

/// Builds a router from a route table: `createRouter(routes, { mode })`.
///
/// `routes` is an array of `{ path, paths?, component?, GET?, POST?, PUT?, DELETE?, CUSTOM? }`
/// objects. `options.mode` is `"hash"`
/// (default), `"history"`, or `"pages"`. In `pages` mode a dynamic route
/// must list its concrete generated URLs in `paths`, for example
/// `{ path: "/blog/:slug", paths: ["/blog/hello"], component }`. A page
/// URL `/a/b` maps to `a/b/index.html` in the app's output. `navigate()`
/// accepts only a declared same-origin absolute path and performs a full
/// document navigation; `{ replace: true }` replaces the current document
/// history entry. Native anchors retain their default browser behavior.
///
/// Returns a plain JS object:
/// - `navigate(path, { replace? })` — updates the URL and the current match.
/// - `back()` — `history.back()`.
/// - `current()` returns `{ route, path, params, query, hash? } | null`.
///   In `hash` and `history` it subscribes to in-document navigation. In
///   `pages` it reads the document URL and includes the fragment in `hash`.
/// - `match(path)` — same shape as `current()`, but for an arbitrary path
///   and without subscribing to anything.
/// - `request(req)` — verb dispatch, see [`dispatch`].
/// - `View` mounts the matching component once per document in `pages` and
///   follows in-document navigation in the other two modes.
#[wasm_bindgen(js_name = createRouter)]
pub fn create_router(routes: JsValue, options: JsValue) -> Result<JsValue, JsValue> {
    let routes: js_sys::Array = routes
        .dyn_into()
        .map_err(|_| JsValue::from_str("chroma: createRouter expects an array of routes"))?;

    let mode = match options
        .dyn_ref::<js_sys::Object>()
        .and_then(|o| get(o, "mode").as_string())
        .as_deref()
    {
        Some("pages") => RoutingMode::Pages,
        Some("history") => RoutingMode::History,
        _ => RoutingMode::Hash,
    };

    // Pages read the document URL directly. Only in-document routers need
    // a location signal and a listener that updates it on browser navigation.
    let location_id = (mode != RoutingMode::Pages)
        .then(|| signals::create_signal(JsValue::from_str(&current_location(mode))));
    if let (Some(window), Some(id)) = (web_sys::window(), location_id) {
        let listener: js_sys::Function = Closure::<dyn Fn()>::new(move || {
            signals::write_signal(id, JsValue::from_str(&current_location(mode)));
        })
        .into_js_value()
        .unchecked_into();
        let event_name = if mode == RoutingMode::History { "popstate" } else { "hashchange" };
        window.add_event_listener_with_callback(event_name, &listener).ok();
    }

    let router = js_sys::Object::new();

    {
        let nav_routes = routes.clone();
        let navigate: js_sys::Function = Closure::<dyn Fn(JsValue, JsValue)>::new(move |path: JsValue, opts: JsValue| {
            let Some(path) = path.as_string() else {
                crate::trace::log_error("chroma: router.navigate expects a string path");
                return;
            };
            let replace = opts
                .dyn_ref::<js_sys::Object>()
                .map(|o| get(o, "replace").is_truthy())
                .unwrap_or(false);
            if mode == RoutingMode::Pages && build_match_result(&nav_routes, &path, mode).is_null() {
                crate::trace::log_error("chroma: pages navigation expects a declared same-origin absolute path");
                return;
            }
            navigate_to(mode, &path, replace);
            if let Some(id) = location_id {
                signals::write_signal(id, JsValue::from_str(&current_location(mode)));
            }
        })
        .into_js_value()
        .unchecked_into();
        set_fn(&router, "navigate", navigate)?;
    }

    {
        let back: js_sys::Function = Closure::<dyn Fn()>::new(|| {
            if let Some(window) = web_sys::window()
                && let Ok(history) = window.history()
            {
                history.back().ok();
            }
        })
        .into_js_value()
        .unchecked_into();
        set_fn(&router, "back", back)?;
    }

    {
        let current_routes = routes.clone();
        let current: js_sys::Function = Closure::<dyn Fn() -> JsValue>::new(move || {
            let location = match location_id {
                Some(id) => signals::read_signal(id).as_string().unwrap_or_default(),
                None => current_location(mode),
            };
            build_match_result(&current_routes, &location, mode)
        })
        .into_js_value()
        .unchecked_into();
        set_fn(&router, "current", current)?;
    }

    {
        let match_routes = routes.clone();
        let match_fn: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(move |path: JsValue| {
            let path = path.as_string().unwrap_or_default();
            build_match_result(&match_routes, &path, mode)
        })
        .into_js_value()
        .unchecked_into();
        set_fn(&router, "match", match_fn)?;
    }

    {
        let request_routes = routes.clone();
        let request_fn: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(move |req: JsValue| dispatch(&request_routes, req))
            .into_js_value()
            .unchecked_into();
        set_fn(&router, "request", request_fn)?;
    }

    {
        let view_routes = routes.clone();
        let view: js_sys::Function = Closure::<dyn Fn(JsValue) -> Result<JsValue, JsValue>>::new(move |_props: JsValue| {
            let doc = crate::dom::document()?;
            let root = doc.create_element("div")?;
            root.set_attribute("style", "display: contents")?;
            let slot = doc.create_element("div")?;
            slot.set_attribute("style", "display: contents")?;
            root.append_child(&slot)?;

                // Reading a signal while constructing a page should never cause
                // the whole page to mount again when that signal changes.
                let Some(id) = location_id else {
                    signals::untracked(|| {
                        render_matched_view(
                            &doc,
                            &slot,
                            &view_routes,
                            &current_location(mode),
                            mode,
                        );
                    });
                    return Ok(root.into());
                };

            let bound_routes = view_routes.clone();
            let bound_slot = slot.clone();
            signals::create_binding(
                Closure::<dyn Fn() -> JsValue>::new(move || {
                    let location = signals::read_signal(id);
                    if let Some(doc) = bound_slot.owner_document() {
                        render_matched_view(&doc, &bound_slot, &bound_routes, &location.as_string().unwrap_or_default(), mode);
                    }
                    JsValue::UNDEFINED
                })
                .into_js_value()
                .unchecked_into(),
                BindingTarget::Effect,
            );

            Ok(root.into())
        })
        .into_js_value()
        .unchecked_into();
        set_fn(&router, "View", view)?;
    }

    Ok(router.into())
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn match_path_extracts_named_params() {
        let params = match_path("/apps/:id/files/:name", "/apps/42/files/readme.txt").unwrap();
        assert_eq!(params.get("id"), Some(&"42".to_owned()));
        assert_eq!(params.get("name"), Some(&"readme.txt".to_owned()));
    }

    #[test]
    fn match_path_rejects_wrong_segment_count_or_static_mismatch() {
        assert_eq!(match_path("/apps/:id", "/apps"), None);
        assert_eq!(match_path("/apps/:id", "/apps/1/extra"), None);
        assert_eq!(match_path("/apps/:id", "/other/1"), None);
    }

    #[test]
    fn match_path_wildcard_swallows_the_rest_of_the_path() {
        let params = match_path("/files/*rest", "/files/a/b/c.txt").unwrap();
        assert_eq!(params.get("rest"), Some(&"a/b/c.txt".to_owned()));
    }

    #[test]
    fn match_path_ignores_query_and_hash_on_the_matched_path() {
        assert!(match_path("/apps/:id", "/apps/1?tab=files#top").is_some());
    }

    #[test]
    fn match_path_matches_the_root_pattern() {
        assert_eq!(match_path("/", "/").unwrap().len(), 0);
    }

    #[test]
    fn parse_query_decodes_percent_and_plus_encoding() {
        let query = parse_query("?name=Targ%20Apps&tag=a+b");
        assert_eq!(query.get("name"), Some(&"Targ Apps".to_owned()));
        assert_eq!(query.get("tag"), Some(&"a b".to_owned()));
    }

    #[test]
    fn parse_query_of_an_empty_string_is_empty() {
        assert!(parse_query("").is_empty());
        assert!(parse_query("?").is_empty());
    }

    #[test]
    fn split_page_location_preserves_query_and_fragment_separately() {
        assert_eq!(
            split_page_location("/blog/hello?from=home#comments"),
            ("/blog/hello", "from=home", "#comments")
        );
        assert_eq!(split_page_location("/docs#start"), ("/docs", "", "#start"));
        assert_eq!(split_page_location("/"), ("/", "", ""));
    }

    #[test]
    fn pages_paths_reject_noncanonical_destinations() {
        for path in [
            "//example.com/docs",
            "https://example.com/docs",
            "javascript:alert(1)",
            "/a/../b",
            "/a/%2e%2e/b",
            "/a//b",
            "/a/b/",
            "/a/\tb",
            "/a/%2f/b",
            "/a/%5C/b",
            "/a/%00/b",
            "/a/%/b",
            "/a/%1/b",
            "/a/%1g/b",
        ] {
            assert!(!safe_pages_location(path), "{path}");
        }
        for path in ["/", "/docs", "/a/%20b", "/blog/hello?from=home#comments"] {
            assert!(safe_pages_location(path), "{path}");
        }
    }

    #[test]
    fn decode_component_leaves_a_trailing_incomplete_escape_untouched() {
        assert_eq!(decode_component("100%"), "100%");
        assert_eq!(decode_component("100%2"), "100%2");
    }

    #[test]
    fn method_parse_recognizes_reserved_verbs_case_insensitively() {
        assert_eq!(Method::parse("get"), Method::Get);
        assert_eq!(Method::parse("POST"), Method::Post);
        assert_eq!(Method::parse("Put"), Method::Put);
        assert_eq!(Method::parse("DELETE"), Method::Delete);
        assert_eq!(Method::parse("reload"), Method::Custom);
    }
}

#[cfg(test)]
mod wasm_tests {
    use super::*;
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    fn route(path: &str) -> js_sys::Object {
        let obj = js_sys::Object::new();
        js_sys::Reflect::set(&obj, &"path".into(), &JsValue::from_str(path)).unwrap();
        obj
    }

    #[wasm_bindgen_test]
    fn match_route_js_returns_null_when_it_does_not_match() {
        assert!(match_route_js("/apps/:id".into(), "/nope".into()).is_null());
    }

    #[wasm_bindgen_test]
    fn match_route_js_returns_the_params_object() {
        let result = match_route_js("/apps/:id".into(), "/apps/7".into());
        let obj: js_sys::Object = result.unchecked_into();
        assert_eq!(get(&obj, "id").as_string(), Some("7".into()));
    }

    #[wasm_bindgen_test]
    fn dispatch_returns_404_when_no_route_matches() {
        let routes = js_sys::Array::new();
        let req = js_sys::Object::new();
        js_sys::Reflect::set(&req, &"method".into(), &"GET".into()).unwrap();
        js_sys::Reflect::set(&req, &"path".into(), &"/missing".into()).unwrap();

        let result = dispatch(&routes, req.into());
        let obj: js_sys::Object = result.unchecked_into();
        assert_eq!(get(&obj, "status").as_f64(), Some(404.0));
    }

    #[wasm_bindgen_test]
    fn pages_matching_skips_unlisted_dynamic_values_and_keeps_query_and_hash() {
        let static_route = route("/docs");
        let dynamic_route = route("/blog/:slug");
        let later_static_route = route("/blog/other");
        let paths = js_sys::Array::new();
        paths.push(&JsValue::from_str("/blog/hello"));
        js_sys::Reflect::set(&dynamic_route, &"paths".into(), &paths).unwrap();
        let routes = js_sys::Array::of3(&static_route, &dynamic_route, &later_static_route);

        let result: js_sys::Object = build_match_result(
            &routes,
            "/blog/hello?from=home#comments",
            RoutingMode::Pages,
        )
        .unchecked_into();
        let query: js_sys::Object = get(&result, "query").unchecked_into();
        assert_eq!(get(&query, "from").as_string().as_deref(), Some("home"));
        assert_eq!(
            get(&result, "hash").as_string().as_deref(),
            Some("#comments")
        );

        let result: js_sys::Object =
            build_match_result(&routes, "/docs", RoutingMode::Pages).unchecked_into();
        assert_eq!(get(&result, "hash").as_string().as_deref(), Some(""));

        let result: js_sys::Object =
            build_match_result(&routes, "/blog/other", RoutingMode::Pages).unchecked_into();
        assert_eq!(
            get(&get(&result, "route").unchecked_into(), "path")
                .as_string()
                .as_deref(),
            Some("/blog/other")
        );
        assert!(build_match_result(&routes, "/blog/not-generated", RoutingMode::Pages).is_null());
    }

    #[wasm_bindgen_test]
    fn classic_matching_preserves_the_legacy_hash_shape() {
        let routes = js_sys::Array::of1(&route("/docs"));
        let matched: js_sys::Object =
            build_match_result(&routes, "/docs#start", RoutingMode::Hash).unchecked_into();
        assert_eq!(
            get(&matched, "path").as_string().as_deref(),
            Some("/docs#start")
        );
        assert!(get(&matched, "hash").is_undefined());
    }

    #[wasm_bindgen_test]
    fn dispatch_returns_405_when_the_route_matches_but_lacks_that_verb() {
        let routes = js_sys::Array::of1(&route("/apps/:id"));
        let req = js_sys::Object::new();
        js_sys::Reflect::set(&req, &"method".into(), &"DELETE".into()).unwrap();
        js_sys::Reflect::set(&req, &"path".into(), &"/apps/1".into()).unwrap();

        let result = dispatch(&routes, req.into());
        let obj: js_sys::Object = result.unchecked_into();
        assert_eq!(get(&obj, "status").as_f64(), Some(405.0));
    }

    #[wasm_bindgen_test]
    fn dispatch_calls_the_matching_verb_handler_with_params() {
        let route_obj = route("/apps/:id");
        let handler: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(|req: JsValue| {
            let req: js_sys::Object = req.unchecked_into();
            get(&req, "params")
        })
        .into_js_value()
        .unchecked_into();
        js_sys::Reflect::set(&route_obj, &"GET".into(), &handler).unwrap();

        let routes = js_sys::Array::of1(&route_obj);
        let req = js_sys::Object::new();
        js_sys::Reflect::set(&req, &"method".into(), &"GET".into()).unwrap();
        js_sys::Reflect::set(&req, &"path".into(), &"/apps/9".into()).unwrap();

        let result = dispatch(&routes, req.into());
        let params: js_sys::Object = result.unchecked_into();
        assert_eq!(get(&params, "id").as_string(), Some("9".into()));
    }

    #[wasm_bindgen_test]
    fn dispatch_routes_custom_method_with_the_op_as_first_argument() {
        let route_obj = route("/apps/:id");
        let handler: js_sys::Function = Closure::<dyn Fn(JsValue, JsValue) -> JsValue>::new(|op: JsValue, _req: JsValue| op)
            .into_js_value()
            .unchecked_into();
        js_sys::Reflect::set(&route_obj, &"CUSTOM".into(), &handler).unwrap();

        let routes = js_sys::Array::of1(&route_obj);
        let req = js_sys::Object::new();
        js_sys::Reflect::set(&req, &"method".into(), &"reload".into()).unwrap();
        js_sys::Reflect::set(&req, &"path".into(), &"/apps/9".into()).unwrap();
        js_sys::Reflect::set(&req, &"op".into(), &"reload".into()).unwrap();

        let result = dispatch(&routes, req.into());
        assert_eq!(result.as_string(), Some("reload".into()));
    }

    #[wasm_bindgen_test]
    fn create_router_navigate_updates_current_and_dispatch_finds_the_new_match() {
        let route_obj = route("/apps/:id");
        let component: js_sys::Function = Closure::<dyn Fn(JsValue) -> JsValue>::new(|_props| crate::dom::document().unwrap().create_element("div").unwrap().into())
            .into_js_value()
            .unchecked_into();
        js_sys::Reflect::set(&route_obj, &"component".into(), &component).unwrap();

        let routes = js_sys::Array::of1(&route_obj);
        let options = js_sys::Object::new();
        js_sys::Reflect::set(&options, &"mode".into(), &"hash".into()).unwrap();

        let router: js_sys::Object = create_router(routes.into(), options.into()).unwrap().unchecked_into();

        let navigate: js_sys::Function = get(&router, "navigate").unchecked_into();
        navigate.call1(&JsValue::NULL, &"/apps/5".into()).unwrap();

        let current: js_sys::Function = get(&router, "current").unchecked_into();
        let matched: js_sys::Object = current.call0(&JsValue::NULL).unwrap().unchecked_into();
        assert_eq!(get(&matched, "path").as_string(), Some("/apps/5".into()));
        assert!(get(&matched, "hash").is_undefined());

        let params: js_sys::Object = get(&matched, "params").unchecked_into();
        assert_eq!(get(&params, "id").as_string(), Some("5".into()));
    }

    #[wasm_bindgen_test]
    fn history_mode_keeps_in_document_navigation_and_current_match() {
        let window = web_sys::window().unwrap();
        let location = window.location();
        let original = format!(
            "{}{}{}",
            location.pathname().unwrap_or_default(),
            location.search().unwrap_or_default(),
            location.hash().unwrap_or_default()
        );
        let route_obj = route("/apps/:id");
        let routes = js_sys::Array::of1(&route_obj);
        let options = js_sys::Object::new();
        js_sys::Reflect::set(&options, &"mode".into(), &"history".into()).unwrap();
        let router: js_sys::Object = create_router(routes.into(), options.into())
            .unwrap()
            .unchecked_into();

        let navigate: js_sys::Function = get(&router, "navigate").unchecked_into();
        navigate
            .call1(&JsValue::NULL, &"/apps/6?tab=files".into())
            .unwrap();
        let current: js_sys::Function = get(&router, "current").unchecked_into();
        let matched: js_sys::Object = current.call0(&JsValue::NULL).unwrap().unchecked_into();
        assert_eq!(
            get(&matched, "path").as_string().as_deref(),
            Some("/apps/6")
        );
        assert!(get(&matched, "hash").is_undefined());
        let params: js_sys::Object = get(&matched, "params").unchecked_into();
        assert_eq!(get(&params, "id").as_string().as_deref(), Some("6"));
        let query: js_sys::Object = get(&matched, "query").unchecked_into();
        assert_eq!(get(&query, "tab").as_string().as_deref(), Some("files"));

        window
            .history()
            .unwrap()
            .replace_state_with_url(&JsValue::NULL, "", Some(&original))
            .unwrap();
    }

    #[test]
    fn stream_matcher_preserves_route_contract() {
        let patterns = ["", "/", "//a///:id/", "/a/*rest", "/*", "/:x/:x", "/a/*rest/ignored", "/\u{e9}/:id", "/\u{1f4a1}", "/a/:", "/:x/*rest"];
        let paths = ["", "/", "//", "/a", "/a/", "/a/b", "//a///b/c/", "/a/b?q=1#h", "/\u{e9}/\u{1f4a1}", "/\u{1f4a1}", "/a/%20", "/a?b/c"];
        for pattern in patterns { for path in paths {
            assert_eq!(match_path_stream(pattern, path), match_path_base(pattern, path), "{pattern} {path}");
        }}
    }
}
