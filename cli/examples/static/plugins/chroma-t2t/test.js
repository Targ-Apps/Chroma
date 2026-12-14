/**
 * @chroma/t2t — the test API of `chroma test`.
 *
 * Tests are plain ES modules (`*.test.js` / `*.test.chr`) that import from `@chroma/t2t/test`. The engine bundles each file,
 * opens the page in headless Firefox and this module runs inside it: no Node, no npm, no configuration. Results go back
 * to the engine over `POST /__t2t/report`; `chroma test` prints them and sets the exit code.
 *
 * Kinds of test, one API: unit (pure functions), component (`mount` + `waitFor`), plugin contract, browser app, persistence
 * and snapshots (`./helpers.js`), and visual regression (`screenshot`). Time, randomness, `fetch` and spies are restored after
 * every test, so tests cannot leak into each other.
 */

// The fetch this module was loaded with: tests may stub the global one, the engine channel must not break.
const realFetch = globalThis.fetch?.bind(globalThis);

// ------------------------------------------------------------------------------------------------ registry

/** @typedef {{ name: string, fn: () => any, mode: "run"|"skip"|"only"|"todo", timeout?: number }} TestCase */
/** @typedef {{ name: string, parent: Suite|null, tests: TestCase[], suites: Suite[], before: Function[], after: Function[], beforeEach: Function[], afterEach: Function[], mode: string }} Suite */

const newSuite = (name, parent, mode = "run") => ({ name, parent, tests: [], suites: [], before: [], after: [], beforeEach: [], afterEach: [], mode });
// Every bundle of the page carries its own copy of this module, so the registry lives on `globalThis`.
const S = (globalThis.__chromaT2tState ||= { root: newSuite("", null), current: null, file: "", restores: [], mounted: [] });
const root = S.root;
S.current ||= root;

/** Used by the harness before importing each test file. */
export function __setFile(name) {
    S.file = name;
    S.current = root;
}

function register(name, fn, mode, timeout) {
    if (typeof fn !== "function" && mode !== "todo") throw new TypeError(`test "${name}": the second argument must be a function`);
    S.current.tests.push({ name: String(name), fn, mode, timeout, file: S.file, where: callSite() });
}

/** Defines a test. `test.skip`, `test.only`, `test.todo` and `test.each(table)(name, fn)` are available. */
export function test(name, fn, timeout) {
    register(name, fn, "run", timeout);
}
test.skip = (name, fn) => register(name, fn || (() => {}), "skip");
test.only = (name, fn, timeout) => register(name, fn, "only", timeout);
test.todo = (name) => register(name, null, "todo");
test.each = (table) => (name, fn) => {
    for (const row of table) {
        const args = Array.isArray(row) ? row : [row];
        register(format(name, args), () => fn(...args), "run");
    }
};
export const it = test;

/** Groups tests. Nested groups are allowed. */
export function describe(name, body) {
    const suite = newSuite(String(name), S.current, S.current.mode);
    suite.file = S.file;
    S.current.suites.push(suite);
    const outer = S.current;
    S.current = suite;
    try {
        body();
    } finally {
        S.current = outer;
    }
}
describe.skip = (name, body) => {
    describe(name, body);
    markSkipped(S.current.suites[S.current.suites.length - 1]);
};
describe.only = (name, body) => {
    describe(name, body);
    markOnly(S.current.suites[S.current.suites.length - 1]);
};
const markSkipped = (s) => {
    s.tests.forEach((t) => (t.mode = "skip"));
    s.suites.forEach(markSkipped);
};
const markOnly = (s) => {
    s.tests.forEach((t) => (t.mode = "only"));
    s.suites.forEach(markOnly);
};

export const beforeAll = (fn) => S.current.before.push(fn);
export const afterAll = (fn) => S.current.after.push(fn);
export const beforeEach = (fn) => S.current.beforeEach.push(fn);
export const afterEach = (fn) => S.current.afterEach.push(fn);

function format(template, args) {
    let i = 0;
    return String(template).replace(/%[sdjio%]/g, (m) => (m === "%%" ? "%" : i < args.length ? (m === "%j" || m === "%o" || m === "%i" ? JSON.stringify(args[i++]) : String(args[i++])) : m));
}

/** Stack frames of whoever registered the test; `chroma test` maps them to source lines and drops the runtime's own. */
function callSite() {
    return String(new Error().stack || "").split("\n").slice(2, 10).join("\n");
}

// ------------------------------------------------------------------------------------------------ equality and diff

const isObj = (v) => v !== null && typeof v === "object";
const tag = (v) => Object.prototype.toString.call(v);

/** Deep equality. `strict` also compares prototypes and `undefined` properties. */
export function equals(a, b, strict = false, seen = []) {
    if (Object.is(a, b)) return true;
    if (!isObj(a) || !isObj(b)) return false;
    if (tag(a) !== tag(b)) return false;
    if (strict && Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) return false;
    for (const [x, y] of seen) if (x === a && y === b) return true;
    seen = [...seen, [a, b]];
    if (a instanceof Date) return a.getTime() === b.getTime();
    if (a instanceof RegExp) return String(a) === String(b);
    if (a instanceof Error) return a.message === b.message && a.name === b.name;
    if (a instanceof Map) return a.size === b.size && [...a].every(([k, v]) => b.has(k) && equals(v, b.get(k), strict, seen));
    if (a instanceof Set) return a.size === b.size && [...a].every((v) => b.has(v) || [...b].some((w) => equals(v, w, strict, seen)));
    if (ArrayBuffer.isView(a)) return a.length === b.length && [...a].every((v, i) => Object.is(v, b[i]));
    const ka = Object.keys(a).filter((k) => strict || a[k] !== undefined);
    const kb = Object.keys(b).filter((k) => strict || b[k] !== undefined);
    if (ka.length !== kb.length) return false;
    return ka.every((k) => Object.prototype.hasOwnProperty.call(b, k) && equals(a[k], b[k], strict, seen));
}

/** Readable rendering of a value (cycles and long content are cut). */
export function show(v, depth = 0, seen = []) {
    if (typeof v === "string") return JSON.stringify(v);
    if (typeof v === "function") return `[Function ${v.name || "anonymous"}]`;
    if (typeof v === "bigint") return `${v}n`;
    if (typeof v === "symbol") return String(v);
    if (v instanceof Date) return `Date(${isNaN(v) ? "invalid" : v.toISOString()})`;
    if (v instanceof RegExp || v instanceof Error) return v instanceof Error ? `${v.name}: ${v.message}` : String(v);
    if (!isObj(v)) return String(v);
    if (seen.includes(v)) return "[Circular]";
    if (depth > 4) return Array.isArray(v) ? "[…]" : "{…}";
    seen = [...seen, v];
    if (v instanceof Map) return `Map(${v.size}) {${[...v].map(([k, x]) => `${show(k, depth + 1, seen)} => ${show(x, depth + 1, seen)}`).join(", ")}}`;
    if (v instanceof Set) return `Set(${v.size}) {${[...v].map((x) => show(x, depth + 1, seen)).join(", ")}}`;
    if (typeof Node !== "undefined" && v instanceof Node) return v.nodeType === 1 ? v.outerHTML.slice(0, 200) : String(v.textContent).slice(0, 200);
    const body = Array.isArray(v) ? v.map((x) => show(x, depth + 1, seen)) : Object.keys(v).map((k) => `${/^[$\w]+$/.test(k) ? k : JSON.stringify(k)}: ${show(v[k], depth + 1, seen)}`);
    const out = Array.isArray(v) ? `[${body.join(", ")}]` : `{${body.join(", ")}}`;
    return out.length > 400 ? out.slice(0, 397) + "…" : out;
}

/** First path where two values differ, as `a.b[2]: expected X, received Y`. */
export function firstDifference(expected, received, path = "") {
    if (equals(expected, received)) return null;
    if (isObj(expected) && isObj(received) && tag(expected) === tag(received) && !(expected instanceof Map || expected instanceof Set || expected instanceof Date)) {
        const keys = [...new Set([...Object.keys(expected), ...Object.keys(received)])];
        for (const k of keys) {
            const sub = Array.isArray(expected) ? `${path}[${k}]` : `${path}${path ? "." : ""}${k}`;
            if (!(k in received)) return `${sub}: missing in received (expected ${show(expected[k])})`;
            if (!(k in expected)) return `${sub}: unexpected in received (${show(received[k])})`;
            const d = firstDifference(expected[k], received[k], sub);
            if (d) return d;
        }
    }
    return `${path || "value"}: expected ${show(expected)}, received ${show(received)}`;
}

// ------------------------------------------------------------------------------------------------ expect

export class AssertionError extends Error {
    constructor(message, details = {}) {
        super(message);
        this.name = "AssertionError";
        Object.assign(this, details);
    }
}

const hint = {
    toBe: "Use toEqual to compare objects and arrays by content; toBe compares identity (Object.is).",
    toEqual: "",
};

function matchers(received, negate, label = "") {
    const fail = (message, extra = {}) => {
        throw new AssertionError(message, { expected: extra.expected, received: extra.received, hint: extra.hint, diff: extra.diff });
    };
    const check = (pass, name, expectedText, extra = {}) => {
        if (pass !== negate) return;
        const r = show(received);
        const lead = `${label}expect(${r.length > 60 ? "received" : r})${negate ? ".not" : ""}.${name}(${expectedText})`;
        fail(`${lead}\n  expected: ${negate ? "not " : ""}${extra.expectedShow ?? expectedText}\n  received: ${r}${extra.diff ? `\n  difference: ${extra.diff}` : ""}`, { ...extra, received });
    };
    const m = {
        toBe: (e) => check(Object.is(received, e), "toBe", show(e), { expected: e, hint: !negate && isObj(e) && equals(received, e) ? hint.toBe : undefined }),
        toEqual: (e) => check(equals(received, e), "toEqual", show(e), { expected: e, diff: negate ? undefined : firstDifference(e, received) }),
        toStrictEqual: (e) => check(equals(received, e, true), "toStrictEqual", show(e), { expected: e, diff: negate ? undefined : firstDifference(e, received) }),
        toBeTruthy: () => check(!!received, "toBeTruthy", ""),
        toBeFalsy: () => check(!received, "toBeFalsy", ""),
        toBeNull: () => check(received === null, "toBeNull", ""),
        toBeUndefined: () => check(received === undefined, "toBeUndefined", ""),
        toBeDefined: () => check(received !== undefined, "toBeDefined", ""),
        toBeNaN: () => check(Number.isNaN(received), "toBeNaN", ""),
        toBeGreaterThan: (e) => check(received > e, "toBeGreaterThan", show(e)),
        toBeGreaterThanOrEqual: (e) => check(received >= e, "toBeGreaterThanOrEqual", show(e)),
        toBeLessThan: (e) => check(received < e, "toBeLessThan", show(e)),
        toBeLessThanOrEqual: (e) => check(received <= e, "toBeLessThanOrEqual", show(e)),
        toBeCloseTo: (e, digits = 2) => check(Math.abs(received - e) < 10 ** -digits / 2, "toBeCloseTo", `${show(e)}, ${digits}`),
        toBeInstanceOf: (c) => check(received instanceof c, "toBeInstanceOf", c && c.name),
        toContain: (e) => check(typeof received === "string" ? received.includes(e) : Array.from(received ?? []).includes(e), "toContain", show(e)),
        toContainEqual: (e) => check(Array.from(received ?? []).some((x) => equals(x, e)), "toContainEqual", show(e)),
        toHaveLength: (n) => check(received != null && received.length === n, "toHaveLength", String(n), { diff: `length is ${received?.length}` }),
        toHaveProperty: (path, ...v) => {
            const parts = Array.isArray(path) ? path : String(path).replace(/\[(\d+)\]/g, ".$1").split(".");
            let cur = received;
            let ok = true;
            for (const p of parts) {
                if (cur != null && p in Object(cur)) cur = cur[p];
                else ok = false;
            }
            check(ok && (v.length === 0 || equals(cur, v[0])), "toHaveProperty", v.length ? `${show(path)}, ${show(v[0])}` : show(path));
        },
        toMatch: (re) => check(typeof re === "string" ? String(received).includes(re) : re.test(String(received)), "toMatch", show(re)),
        toMatchObject: (e) => check(subset(e, received), "toMatchObject", show(e), { expected: e }),
        toThrow: (e) => {
            let thrown;
            let did = false;
            try {
                received();
            } catch (err) {
                did = true;
                thrown = err;
            }
            check(did && matchesError(thrown, e), "toThrow", e === undefined ? "" : show(e), { diff: did ? `threw ${show(thrown)}` : "did not throw" });
        },
        toHaveBeenCalled: () => check(spyCalls(received).length > 0, "toHaveBeenCalled", "", { diff: `${spyCalls(received).length} calls` }),
        toHaveBeenCalledTimes: (n) => check(spyCalls(received).length === n, "toHaveBeenCalledTimes", String(n), { diff: `${spyCalls(received).length} calls` }),
        toHaveBeenCalledWith: (...args) => check(spyCalls(received).some((c) => equals(c, args)), "toHaveBeenCalledWith", args.map((a) => show(a)).join(", "), { diff: `calls: ${spyCalls(received).map((c) => `(${c.map((a) => show(a)).join(", ")})`).join(" ") || "none"}` }),
        toHaveBeenNthCalledWith: (n, ...args) => check(equals(spyCalls(received)[n - 1], args), "toHaveBeenNthCalledWith", `${n}, ${args.map((a) => show(a)).join(", ")}`, { diff: `call ${n}: ${show(spyCalls(received)[n - 1])}` }),
        toHaveBeenLastCalledWith: (...args) => check(equals(spyCalls(received).at(-1), args), "toHaveBeenLastCalledWith", args.map((a) => show(a)).join(", "), { diff: `last call: ${show(spyCalls(received).at(-1))}` }),
    };
    return m;
}

function subset(e, r) {
    if (!isObj(e) || !isObj(r)) return equals(e, r);
    return Object.keys(e).every((k) => k in r && subset(e[k], r[k]));
}
function matchesError(err, e) {
    if (e === undefined) return true;
    if (typeof e === "string") return String(err?.message ?? err).includes(e);
    if (e instanceof RegExp) return e.test(String(err?.message ?? err));
    if (typeof e === "function") return err instanceof e;
    if (isObj(e)) return subset(e, err);
    return false;
}
function spyCalls(s) {
    if (!s || !s.mock) throw new AssertionError("expected a spy created with fn() or spyOn()");
    return s.mock.calls;
}

/** `expect(value)`, with `.not`, `.resolves` and `.rejects`. */
export function expect(received) {
    const api = matchers(received, false);
    api.not = matchers(received, true);
    const promised = (negate, resolves) =>
        new Proxy(
            {},
            {
                get: (_, name) => async (...a) => {
                    let value;
                    let settled;
                    try {
                        value = await received;
                        settled = "resolved";
                    } catch (err) {
                        value = err;
                        settled = "rejected";
                    }
                    if (resolves && settled === "rejected") throw new AssertionError(`expect(promise).resolves.${String(name)}: the promise rejected with ${show(value)}`, { hint: "Use .rejects to assert on a rejection." });
                    if (!resolves && settled === "resolved") throw new AssertionError(`expect(promise).rejects.${String(name)}: the promise resolved with ${show(value)}`);
                    return matchers(name === "toThrow" ? () => { throw value; } : value, negate)[name](...a);
                },
            },
        );
    api.resolves = promised(false, true);
    api.rejects = promised(false, false);
    return api;
}
/** Soft guard for tests that must show a custom failure. */
export function fail(message) {
    throw new AssertionError(message);
}

// ------------------------------------------------------------------------------------------------ spies, fakes, time, randomness

const restores = S.restores;
const onRestore = (fn) => restores.push(fn);

/** A spy. Calls are in `.mock.calls`, results in `.mock.results`. */
export function fn(impl) {
    let implementation = impl;
    const once = [];
    const spy = function (...args) {
        spy.mock.calls.push(args);
        spy.mock.instances.push(this);
        let result;
        try {
            const f = once.length ? once.shift() : implementation;
            result = f ? f.apply(this, args) : undefined;
            spy.mock.results.push({ type: "return", value: result });
        } catch (error) {
            spy.mock.results.push({ type: "throw", value: error });
            throw error;
        }
        return result;
    };
    spy.mock = { calls: [], results: [], instances: [] };
    spy.mockImplementation = (f) => ((implementation = f), spy);
    spy.mockImplementationOnce = (f) => (once.push(f), spy);
    spy.mockReturnValue = (v) => ((implementation = () => v), spy);
    spy.mockReturnValueOnce = (v) => (once.push(() => v), spy);
    spy.mockResolvedValue = (v) => ((implementation = () => Promise.resolve(v)), spy);
    spy.mockRejectedValue = (v) => ((implementation = () => Promise.reject(v)), spy);
    spy.mockResolvedValueOnce = (v) => (once.push(() => Promise.resolve(v)), spy);
    spy.mockRejectedValueOnce = (v) => (once.push(() => Promise.reject(v)), spy);
    spy.mockClear = () => ((spy.mock = { calls: [], results: [], instances: [] }), spy);
    spy.mockReset = () => (spy.mockClear(), (implementation = undefined), once.splice(0), spy);
    return spy;
}

/** Replaces `object[method]` with a spy that calls through; restored after the test. */
export function spyOn(object, method) {
    const original = object[method];
    if (typeof original !== "function") throw new TypeError(`spyOn: ${String(method)} is not a function`);
    const spy = fn(function (...args) {
        return original.apply(this, args);
    });
    object[method] = spy;
    spy.mockRestore = () => (object[method] = original);
    onRestore(spy.mockRestore);
    return spy;
}

/** Marks the current test as skipped from inside it (a service it needs is not there). */
export function skip(reason = "") {
    const e = new Error(reason || "skipped");
    e.__t2tSkip = true;
    throw e;
}

let envCache;
/** Value of the environment variable `CHROMA_TEST_<name>` of the machine running `chroma test`, or `undefined`. */
export async function testEnv(name) {
    envCache ||= realFetch("/__t2t/env").then((r) => r.json()).catch(() => ({}));
    return (await envCache)[name];
}

/** Runs `fn` when the current test ends (also if it failed): put back whatever the test changed. */
export const cleanup = onRestore;

/** Replaces a global (e.g. `fetch`) for the current test only. */
export function stubGlobal(name, value) {
    const had = Object.prototype.hasOwnProperty.call(globalThis, name);
    const original = globalThis[name];
    globalThis[name] = value;
    onRestore(() => (had ? (globalThis[name] = original) : delete globalThis[name]));
    return value;
}

/** Same seed, same numbers: replaces `Math.random` (mulberry32) until the test ends. */
export function seedRandom(seed = 1) {
    let a = seed >>> 0;
    const original = Math.random;
    Math.random = () => {
        a = (a + 0x6d2b79f5) >>> 0;
        let t = a;
        t = Math.imul(t ^ (t >>> 15), t | 1);
        t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
    onRestore(() => (Math.random = original));
}

/**
 * Controls `setTimeout`, `setInterval`, `Date` and `performance.now`. Returns `{ advance(ms), runAll(), now() }`.
 * Everything is restored when the test ends.
 */
export function useFakeTime(start = 0) {
    const real = { setTimeout, clearTimeout, setInterval, clearInterval, Date, now: performance.now.bind(performance) };
    let now = start;
    let seq = 0;
    const timers = new Map();
    const add = (cb, ms, repeat, args) => {
        const id = ++seq;
        timers.set(id, { cb, at: now + Math.max(0, +ms || 0), every: repeat ? Math.max(1, +ms || 0) : 0, args });
        return id;
    };
    globalThis.setTimeout = (cb, ms, ...a) => add(cb, ms, false, a);
    globalThis.setInterval = (cb, ms, ...a) => add(cb, ms, true, a);
    globalThis.clearTimeout = globalThis.clearInterval = (id) => void timers.delete(id);
    const FakeDate = class extends real.Date {
        constructor(...a) {
            a.length ? super(...a) : super(now);
        }
        static now() {
            return now;
        }
    };
    globalThis.Date = FakeDate;
    performance.now = () => now;
    const step = (limit) => {
        for (;;) {
            let next = null;
            for (const [id, t] of timers) if (t.at <= limit && (!next || t.at < next[1].at)) next = [id, t];
            if (!next) break;
            const [id, t] = next;
            now = t.at;
            if (t.every) t.at += t.every;
            else timers.delete(id);
            t.cb(...t.args);
        }
        now = Math.max(now, limit);
    };
    onRestore(() => {
        Object.assign(globalThis, { setTimeout: real.setTimeout, clearTimeout: real.clearTimeout, setInterval: real.setInterval, clearInterval: real.clearInterval, Date: real.Date });
        performance.now = real.now;
    });
    return {
        advance: async (ms) => {
            step(now + ms);
            await Promise.resolve();
        },
        runAll: () => {
            let guard = 0;
            while (timers.size && guard++ < 10000) step(Math.min(...[...timers.values()].map((t) => t.at)));
        },
        now: () => now,
        pending: () => timers.size,
    };
}

// ------------------------------------------------------------------------------------------------ DOM and components

const mounted = S.mounted;

/**
 * Mounts something in a fresh container and returns `{ container, $, $$, text(), html(), unmount() }`.
 * `target` can be an HTML string, a DOM node, or a function `(container) => void | Node | (() => void)` such as a
 * component renderer; the function receives the container and may return a cleanup.
 */
export function mount(target, options = {}) {
    const container = document.createElement("div");
    container.setAttribute("data-t2t-mount", "");
    (options.parent || document.body).appendChild(container);
    let cleanup = null;
    if (typeof target === "string") container.innerHTML = target;
    else if (target instanceof Node) container.appendChild(target);
    else if (typeof target === "function") {
        const r = target(container);
        if (r instanceof Node) container.appendChild(r);
        else if (typeof r === "function") cleanup = r;
    }
    const handle = {
        container,
        $: (s) => container.querySelector(s),
        $$: (s) => [...container.querySelectorAll(s)],
        text: () => container.textContent,
        html: () => container.innerHTML,
        unmount() {
            if (cleanup) cleanup();
            container.remove();
        },
    };
    mounted.push(handle);
    return handle;
}

/** Waits until `check()` returns a truthy value (or stops throwing). Fails with the last error after `timeout` ms. */
export async function waitFor(check, { timeout = 2000, interval = 10 } = {}) {
    const start = performance.now();
    let last;
    for (;;) {
        try {
            const v = await check();
            if (v || v === undefined) return v;
            last = new Error("condition is still false");
        } catch (e) {
            last = e;
        }
        if (performance.now() - start > timeout) throw new AssertionError(`waitFor timed out after ${timeout} ms: ${last?.message ?? last}`);
        await new Promise((r) => (realSetTimeout || setTimeout)(r, interval));
    }
}
const realSetTimeout = globalThis.setTimeout.bind(globalThis);

/** Lets pending promise callbacks and one animation frame (reactivity, DOM updates) run. */
export const flush = async () => {
    await Promise.resolve();
    await new Promise((r) => (typeof requestAnimationFrame === "function" ? requestAnimationFrame(() => r()) : realSetTimeout(r, 0)));
    await Promise.resolve();
};

/** Dispatches a user-like event and flushes. */
export async function click(el) {
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    await flush();
}
export async function type(el, text) {
    el.focus?.();
    el.value = text;
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    await flush();
}

// ------------------------------------------------------------------------------------------------ visual regression

/**
 * Takes a screenshot of the page through the engine and compares it with `tests/__visual__/<name>.png`.
 * The first run writes the baseline; later runs fail when more than `threshold` (default 0.1 %) of pixels differ.
 * Update baselines with `chroma test --update-visual`.
 */
export async function screenshot(name, { threshold = 0.001 } = {}) {
    const r = await realFetch("/__t2t/screenshot", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ name, threshold }) });
    const body = await r.json();
    if (!body.ok) throw new AssertionError(`screenshot "${name}": ${body.error}`, { hint: body.hint });
    return body;
}

// ------------------------------------------------------------------------------------------------ runner

const hasOnly = (suite) => suite.tests.some((t) => t.mode === "only") || suite.suites.some(hasOnly);

async function withTimeout(promise, ms, what) {
    let timer;
    const timeout = new Promise((_, rej) => (timer = realSetTimeout(() => rej(new AssertionError(`${what} did not finish within ${ms} ms`, { hint: "Await your promises, or raise the limit: test(name, fn, ms)." })), ms)));
    try {
        return await Promise.race([promise, timeout]);
    } finally {
        clearTimeout(timer);
    }
}

function restoreAll() {
    while (restores.length) {
        try {
            restores.pop()();
        } catch {}
    }
    while (mounted.length) {
        try {
            mounted.pop().unmount();
        } catch {}
    }
}

const describeError = (err) => ({
    message: String(err?.message ?? err),
    hint: err?.hint,
    stack: String(err?.stack ?? "").split("\n").slice(0, 10).join("\n"),
    expected: err?.expected === undefined ? undefined : show(err.expected),
    received: err?.received === undefined ? undefined : show(err.received),
});

/**
 * Runs everything registered since the last `__setFile`; `emit(event)` receives `{type:'test', ...}` per test.
 * @param {{ filter?: string, defaultTimeout?: number, emit: (e: object) => void }} options
 */
export async function run({ filter = "", defaultTimeout = 5000, emit }) {
    const only = hasOnly(root);
    const pattern = filter ? new RegExp(filter, "i") : null;
    const hooks = (suite, key) => {
        const chain = [];
        for (let s = suite; s; s = s.parent) chain.unshift(s);
        return chain.flatMap((s) => s[key]);
    };
    async function runSuite(suite, trail) {
        const names = suite.name ? [...trail, suite.name] : trail;
        const selected = (t) => (t.mode === "skip" || t.mode === "todo" || (only && t.mode !== "only") ? false : !pattern || pattern.test([...names, t.name].join(" ")));
        let ran = false;
        for (const t of suite.tests) {
            const full = [...names, t.name].join(" › ");
            if (t.mode === "todo" || t.mode === "skip" || (only && t.mode !== "only") || (pattern && !pattern.test([...names, t.name].join(" ")))) {
                emit({ type: "test", file: t.file, name: full, status: t.mode === "todo" ? "todo" : "skipped", ms: 0 });
                continue;
            }
            if (!ran) {
                for (const h of suite.before) await h();
                ran = true;
            }
            const started = performance.now();
            const limit = t.timeout || defaultTimeout;
            let error = null;
            try {
                for (const h of hooks(suite, "beforeEach")) await withTimeout(Promise.resolve(h()), limit, "beforeEach");
                await withTimeout(Promise.resolve(t.fn()), limit, `test "${t.name}"`);
            } catch (err) {
                error = err;
            }
            try {
                for (const h of hooks(suite, "afterEach").reverse()) await h();
            } catch (err) {
                error ||= err;
            }
            restoreAll();
            const skipped = !!error?.__t2tSkip;
            emit({ type: "test", file: t.file, name: full, where: t.where, status: skipped ? "skipped" : error ? "failed" : "passed", ms: Math.round(performance.now() - started), reason: skipped ? error.message : undefined, error: error && !skipped ? describeError(error) : undefined });
        }
        for (const s of suite.suites) await runSuite(s, names);
        if (ran) for (const h of suite.after) await h();
    }
    await runSuite(root, []);
    root.tests.length = 0;
    root.suites.length = 0;
    root.before.length = root.after.length = root.beforeEach.length = root.afterEach.length = 0;
}

export { assertPersistRoundTrip, smokeSnapshot, createPersistRoundTrip, createSnapshotSmoke } from "./helpers.js";

export const vi = { fn, spyOn, stubGlobal, useFakeTime, seedRandom };
