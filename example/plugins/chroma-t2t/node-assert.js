/**
 * `import assert from "node:assert/strict"` (and `"node:assert"`) for `chroma test`: the strict flavour, because that is what
 * `assert/strict` is and what Chroma code should use. Failures are `AssertionError`s with expected/received like `expect`.
 */
import { expect, equals, show, AssertionError, firstDifference } from "@chroma/t2t/test";

const fail = (message, details) => {
    throw new AssertionError(message, details);
};
const text = (message, fallback) => (message instanceof Error ? message.message : (message ?? fallback));

function matchesExpected(error, expected) {
    if (expected === undefined) return true;
    if (typeof expected === "function") return expected.prototype !== undefined && error instanceof expected ? true : expected.prototype === undefined ? expected(error) === true : false;
    if (expected instanceof RegExp) return expected.test(String(error?.message ?? error)) || expected.test(String(error));
    if (typeof expected === "object") return Object.entries(expected).every(([k, v]) => (v instanceof RegExp ? v.test(String(error?.[k])) : equals(error?.[k], v, true)));
    return false;
}

export function ok(value, message) {
    if (!value) fail(text(message, `expected a truthy value, received ${show(value)}`), { expected: true, received: value });
}
export function equal(actual, expected, message) {
    if (!Object.is(actual, expected)) fail(text(message, `expected ${show(expected)}, received ${show(actual)}`), { expected, received: actual });
}
export const strictEqual = equal;
export function notEqual(actual, expected, message) {
    if (Object.is(actual, expected)) fail(text(message, `expected a value other than ${show(expected)}`), { expected, received: actual });
}
export const notStrictEqual = notEqual;
export function deepEqual(actual, expected, message) {
    if (!equals(actual, expected, true)) fail(text(message, `values differ — ${firstDifference(expected, actual)}`), { expected, received: actual, diff: firstDifference(expected, actual) });
}
export const deepStrictEqual = deepEqual;
export function notDeepEqual(actual, expected, message) {
    if (equals(actual, expected, true)) fail(text(message, `expected values to differ, both are ${show(actual)}`), { expected, received: actual });
}
export const notDeepStrictEqual = notDeepEqual;
export function match(actual, pattern, message) {
    if (typeof actual !== "string" || !pattern.test(actual)) fail(text(message, `expected ${show(actual)} to match ${pattern}`), { expected: pattern, received: actual });
}
export function doesNotMatch(actual, pattern, message) {
    if (typeof actual === "string" && pattern.test(actual)) fail(text(message, `expected ${show(actual)} not to match ${pattern}`), { expected: pattern, received: actual });
}
export function throws(fn, expected, message) {
    try {
        fn();
    } catch (error) {
        if (!matchesExpected(error, expected)) fail(text(message, `the thrown error ${show(error)} does not match ${show(expected)}`), { expected, received: error });
        return;
    }
    fail(text(typeof expected === "string" ? expected : message, "expected the function to throw"));
}
export function doesNotThrow(fn, message) {
    try {
        fn();
    } catch (error) {
        fail(text(message, `expected no error, received ${show(error)}`), { received: error });
    }
}
export async function rejects(promiseOrFn, expected, message) {
    let error;
    let rejected = false;
    try {
        await (typeof promiseOrFn === "function" ? promiseOrFn() : promiseOrFn);
    } catch (e) {
        rejected = true;
        error = e;
    }
    if (!rejected) fail(text(typeof expected === "string" ? expected : message, "expected the promise to reject"));
    if (!matchesExpected(error, expected)) fail(text(message, `the rejection ${show(error)} does not match ${show(expected)}`), { expected, received: error });
}
export async function doesNotReject(promiseOrFn, message) {
    try {
        await (typeof promiseOrFn === "function" ? promiseOrFn() : promiseOrFn);
    } catch (error) {
        fail(text(message, `expected no rejection, received ${show(error)}`), { received: error });
    }
}
export function ifError(value) {
    if (value !== null && value !== undefined) throw value instanceof Error ? value : new AssertionError(`ifError got ${show(value)}`);
}
export { fail };

const assert = Object.assign((value, message) => ok(value, message), {
    ok, equal, strictEqual, notEqual, notStrictEqual, deepEqual, deepStrictEqual, notDeepEqual, notDeepStrictEqual,
    match, doesNotMatch, throws, doesNotThrow, rejects, doesNotReject, ifError, fail, AssertionError, strict: null,
});
assert.strict = assert;
export default assert;
