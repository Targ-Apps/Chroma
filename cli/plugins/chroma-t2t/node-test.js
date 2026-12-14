/**
 * `import test, { describe, it, before, after, beforeEach, afterEach } from "node:test"` for `chroma test`.
 *
 * Lets a suite written for `node --test` run unchanged in the browser: `chroma test` maps `node:test` to this file. Supported:
 * `test`/`it`/`describe` (with `{ skip, todo, timeout }` options, `.skip`, `.only`, `.todo`), the four hooks, a test context `t`
 * with `name`, `diagnostic()`, `skip()` and `todo()`. Not supported (it says so when used): subtests (`t.test`), `mock`.
 */
import { test as t2tTest, describe as t2tDescribe, beforeAll, afterAll, beforeEach as t2tBeforeEach, afterEach as t2tAfterEach, skip as skipTest } from "@chroma/t2t/test";

const split = (a, b) => (typeof a === "function" || a === undefined ? [{}, a] : [a || {}, b]);

function define(kind, name, a, b) {
    const [options, fn] = split(a, b);
    const target = kind === "test" ? t2tTest : t2tDescribe;
    if (options.skip) return (kind === "test" ? t2tTest.skip : t2tDescribe.skip)(name, fn || (() => {}));
    if (options.todo) return kind === "test" ? t2tTest.todo(name) : t2tDescribe.skip(name, fn || (() => {}));
    if (kind === "test") {
        const timeout = typeof options.timeout === "number" && options.timeout > 0 && options.timeout !== Infinity ? options.timeout : undefined;
        return target(name, () => runWithContext(name, fn), timeout);
    }
    return target(name, fn || (() => {}));
}

function runWithContext(name, fn) {
    const context = {
        name,
        diagnostic() {},
        skip: (reason) => skipTest(typeof reason === "string" ? reason : "skipped by the test"),
        todo: () => {},
        test() {
            throw new Error("node:test subtests (t.test) are not supported by chroma test: write them as separate tests or a describe block.");
        },
        get mock() {
            throw new Error("node:test mock is not supported by chroma test: use fn(), spyOn() and stubGlobal() from @chroma/t2t/test.");
        },
    };
    if (fn.length >= 2) {
        // callback style: (t, done)
        return new Promise((resolve, reject) => fn(context, (error) => (error ? reject(error) : resolve())));
    }
    return fn(context);
}

export function test(name, a, b) {
    return define("test", name, a, b);
}
test.skip = (name, a, b) => t2tTest.skip(name, split(a, b)[1] || (() => {}));
test.todo = (name) => t2tTest.todo(name);
test.only = (name, a, b) => t2tTest.only(name, () => runWithContext(name, split(a, b)[1]));
export const it = test;
export function describe(name, a, b) {
    return define("describe", name, a, b);
}
describe.skip = (name, a, b) => t2tDescribe.skip(name, split(a, b)[1] || (() => {}));
describe.only = (name, a, b) => t2tDescribe.only(name, split(a, b)[1] || (() => {}));
export const suite = describe;
export const before = (fn) => beforeAll(fn);
export const after = (fn) => afterAll(fn);
export const beforeEach = (fn) => t2tBeforeEach(fn);
export const afterEach = (fn) => t2tAfterEach(fn);
export default test;
