/**
 * @chroma/t2t — test-to-test utilities for Chroma apps.
 *
 * Canonical source: Chroma-t2t/. Two parts:
 *   - `@chroma/t2t/test` (test.js): the test API that `chroma test` runs in headless Firefox.
 *   - this module: the in-app dev helpers (`bootstrapT2t`: persist round-trip and snapshot smoke checks on `globalThis`).
 */

import {
    assertPersistRoundTrip,
    createPersistRoundTrip,
    createSnapshotSmoke,
    smokeSnapshot,
} from "./helpers.js";

const DEFAULT_GLOBAL_KEY = "__chromaT2t";

/**
 * @typedef {import("./helpers.js").PersistAdapters} PersistAdapters
 * @typedef {import("./helpers.js").PersistRoundTripOptions} PersistRoundTripOptions
 */

/**
 * @typedef {object} BootstrapT2tOptions
 * @property {boolean} [exposeGlobal=true]
 * @property {string} [globalKey="__chromaT2t"]
 * @property {{ adapters: PersistAdapters, seed?: Record<string, unknown>, verify?: (snapshot: object) => void }} [persist]
 * @property {{ getSnapshot: () => object, collectionKeys: string[] }} [snapshot]
 */

/**
 * Build the t2t API from bootstrap options.
 * @param {BootstrapT2tOptions} [options]
 */
export function createTestApi(options = {}) {
    const assertPersist =
        options.persist?.adapters
            ? createPersistRoundTrip(options.persist.adapters, {
                  seed: options.persist.seed,
                  verify: options.persist.verify,
              })
            : async () => ({
                  ok: false,
                  skipped: true,
                  reason: "No persist adapters configured — pass options.persist.adapters to bootstrapT2t.",
              });

    const smoke =
        options.snapshot?.getSnapshot && options.snapshot?.collectionKeys
            ? createSnapshotSmoke(
                  options.snapshot.getSnapshot,
                  options.snapshot.collectionKeys,
              )
            : () => ({
                  ok: false,
                  skipped: true,
                  reason: "No snapshot hook configured — pass options.snapshot to bootstrapT2t.",
              });

    async function runAll(runOptions = {}) {
        const results = { smoke: null, persist: null };

        const smokeFn = runOptions.smokeSnapshot ?? smoke;
        const persistFn = runOptions.assertPersistRoundTrip ?? assertPersist;

        results.smoke = smokeFn();
        results.persist = await persistFn();

        if (results.smoke?.skipped === true && results.persist?.skipped === true) {
            throw new Error(
                "runAll: configure options.snapshot and/or options.persist before calling runAll().",
            );
        }

        return { ok: true, results };
    }

    return {
        smokeSnapshot: smoke,
        assertPersistRoundTrip: assertPersist,
        runAll,
        command: "chroma test",
    };
}

/**
 * Bootstrap dev/test utilities for Chroma apps.
 * @param {BootstrapT2tOptions} [options]
 */
export async function bootstrapT2t(options = {}) {
    const globalKey = options.globalKey ?? DEFAULT_GLOBAL_KEY;
    const api = createTestApi(options);

    if (options.exposeGlobal !== false && typeof globalThis !== "undefined") {
        globalThis[globalKey] = api;
    }

    if (typeof console !== "undefined") {
        console.info(
            `[chroma-t2t] Ready — globalThis.${globalKey}.runAll() in the console, or "${api.command}" from the terminal`,
        );
    }

    return api;
}

export {
    assertPersistRoundTrip,
    createPersistRoundTrip,
    createSnapshotSmoke,
    smokeSnapshot,
};

/** Chroma plugin contract — see chroma.plugin.json */
export const plugin = {
    name: "chroma-t2t",
    capabilities: ["testing", "dev-tools"],
    hooks: {
        bootstrap: bootstrapT2t,
    },
};

export default plugin;
