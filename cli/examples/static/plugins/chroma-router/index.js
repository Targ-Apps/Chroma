/**
 * @chroma/router — HTTP-like routing for Chroma apps (browser JS, NOT Node).
 *
 * Reserved methods: GET, POST, PUT, DELETE, CUSTOM.
 * CUSTOM handlers receive (req, operation) where operation comes from
 * the X-Custom-Operation header or req.customOperation.
 */

/** @type {readonly ["GET", "POST", "PUT", "DELETE", "CUSTOM"]} */
export const CHROMA_METHODS = Object.freeze(["GET", "POST", "PUT", "DELETE", "CUSTOM"]);

const METHOD_SET = new Set(CHROMA_METHODS);
const API_PREFIX = "/api";
const FETCH_HIJACKS = new WeakMap();

function warnNativeApi() {
    console.warn("[ChromaRouter] A local /api request reached the network. " +
        "@chroma/router only simulates API handlers in the browser. " +
        "Register a handler and enable interception, or configure a server endpoint.");
}

function isLocalApi(url, origin) {
    return url.origin === origin && (url.pathname === API_PREFIX || url.pathname.startsWith(API_PREFIX + "/"));
}

// Observe completed network requests without changing fetch before bootstrap.
function observeNativeApi() {
    if (typeof window === "undefined" || !window.PerformanceObserver?.supportedEntryTypes?.includes("resource")) {
        return false;
    }
    const origin = window.location.origin;
    const observer = new window.PerformanceObserver((list) => {
        for (const entry of list.getEntries()) {
            if (entry.initiatorType === "fetch" && isLocalApi(new URL(entry.name), origin)) warnNativeApi();
        }
    });
    observer.observe({ entryTypes: ["resource"] });
    return true;
}

const observingNativeApi = observeNativeApi();

function chromaRouterDebug(...args) {
    if (globalThis.__CHROMA_DEBUG__) {
        console.log(...args);
    }
}

/**
 * Converts a file path under api/ to a route path.
 * @example filePathToRoute("users/[id]/GET.js") => "/api/users/:id"
 */
export function filePathToRoute(relPath) {
    const normalized = relPath.replace(/\\/g, "/").replace(/^\.\//, "");
    const withoutExtension = normalized.replace(/\.(?:js|chr)$/, "");
    if (withoutExtension === normalized) return null;

    const segments = withoutExtension.split("/");
    const leaf = segments.at(-1) ?? "";
    if (METHOD_SET.has(leaf)) segments.pop();
    else if (/^[A-Z]+$/.test(leaf)) return null;
    const route = segments
        .map((segment) => segment.replace(/^\[([^\]]+)\]$/, ":$1"))
        .join("/");
    return `/api${route ? `/${route}` : ""}`;
}

/**
 * Parses routes-manifest.json entries into { path, module } pairs.
 * @param {{ routes?: Array<{ path: string, module: string }> }} manifest
 */
export function parseRoutesManifest(manifest) {
    return (manifest.routes ?? []).map((entry) => ({
        path: entry.path,
        module: entry.module,
    }));
}

export class ChromaRouter {
    constructor() {
        /** @type {Array<{ path: string, regex: RegExp, paramNames: string[], handlers: Record<string, Function> }>} */
        this.routes = [];
        /** @type {Map<string, { path: string, regex: RegExp, paramNames: string[], handlers: Record<string, Function> }>} */
        this._byPath = new Map();
        this._hasApiRoutes = false;
        /** @type {{ window: Window, originalFetch: typeof window.fetch, wrapper: typeof window.fetch, routers: Set<ChromaRouter> } | null} */
        this._fetchState = null;
    }

    /**
     * @param {string} pathname
     * @returns {{ route: { path: string, regex: RegExp, paramNames: string[], handlers: Record<string, Function> }, match: RegExpExecArray } | null}
     */
    _matchPathname(pathname) {
        for (const route of this.routes) {
            const match = route.regex.exec(pathname);
            if (match) return { route, match };
        }
        return null;
    }

    _routesOverlap(leftPath, rightPath) {
        const left = leftPath.split("/");
        const right = rightPath.split("/");
        if (left.length !== right.length) return false;
        return left.every((segment, index) => {
            const other = right[index];
            const leftParam = segment.startsWith(":") && segment.length > 1;
            const rightParam = other.startsWith(":") && other.length > 1;
            return leftParam || rightParam || segment === other;
        });
    }

    _compareSpecificity(left, right) {
        const leftSegments = left.path.split("/");
        const rightSegments = right.path.split("/");
        const length = Math.min(leftSegments.length, rightSegments.length);
        for (let index = 0; index < length; index += 1) {
            const leftStatic = !(leftSegments[index].startsWith(":") && leftSegments[index].length > 1);
            const rightStatic = !(rightSegments[index].startsWith(":") && rightSegments[index].length > 1);
            if (leftStatic !== rightStatic) return leftStatic ? -1 : 1;
        }
        return rightSegments.length - leftSegments.length;
    }

    /**
     * @param {string} routePath e.g. "/api/users/:id"
     * @param {Record<string, Function>} handlers module with GET, POST, …
     */
    registerRoute(routePath, handlers) {
        const existing = this._byPath.get(routePath);
        if (existing) {
            Object.assign(existing.handlers, handlers);
            return;
        }

        const paramNames = [];
        const regexString = routePath.split("/").map((segment) => {
            if (segment.startsWith(":") && segment.length > 1) {
                paramNames.push(segment.slice(1));
                return "([^/]+)";
            }
            return segment.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        }).join("/");

        const entry = {
            path: routePath,
            regex: new RegExp(`^${regexString}$`),
            paramNames,
            handlers: { ...handlers },
        };
        this._byPath.set(routePath, entry);
        this.routes.push(entry);
        for (const route of this.routes.slice(0, -1)) {
            if (this._routesOverlap(route.path, routePath)) {
                console.warn(`[ChromaRouter] Overlapping routes: ${route.path} and ${routePath}; the more specific route wins.`);
            }
        }
        this.routes.sort((left, right) => this._compareSpecificity(left, right));
        if (routePath === API_PREFIX || routePath.startsWith(`${API_PREFIX}/`)) {
            this._hasApiRoutes = true;
        }
    }

    /**
     * @param {Array<{ path: string, handlers: Record<string, Function> }>} entries
     */
    registerRoutes(entries) {
        for (const { path, handlers } of entries) {
            this.registerRoute(path, handlers);
        }
    }

    /**
     * Dynamic import by manifest paths.
     * @param {Array<{ path: string, module: string }>} entries
     */
    async loadFromManifest(entries) {
        const byPath = new Map();

        for (const { path, module: mod } of entries) {
            const handlers = await import(mod);
            const routePath = path.includes("/api") ? path : `/api${path.startsWith("/") ? path : `/${path}`}`;
            if (!byPath.has(routePath)) byPath.set(routePath, {});
            Object.assign(byPath.get(routePath), handlers);
        }

        for (const [routePath, handlers] of byPath) {
            this.registerRoute(routePath, handlers);
        }
    }

    /**
     * @param {string} method
     * @param {string} url
     * @param {any} [body]
     * @param {string | null} [customOperation]
     */
    async dispatch(method, url, body = null, customOperation = null) {
        const upper = method.toUpperCase();
        if (!METHOD_SET.has(upper)) {
            return { status: 405, error: `Method ${method} Not Allowed` };
        }

        const urlObj = new URL(url, typeof window !== "undefined" ? window.location.origin : "http://localhost");
        const path = urlObj.pathname;
        const query = Object.fromEntries(urlObj.searchParams.entries());

        const matched = this._matchPathname(path);
        if (!matched) {
            return { status: 404, error: "Not Found" };
        }

        const { route, match } = matched;
        const params = {};
        route.paramNames.forEach((name, i) => {
            params[name] = match[i + 1];
        });

        const handler = route.handlers[upper];
        if (!handler) {
            return { status: 405, error: `Method ${upper} Not Allowed on ${path}` };
        }

        const req = { method: upper, url, path, params, query, body, customOperation };

        try {
            const response =
                upper === "CUSTOM" ? await handler(req, customOperation) : await handler(req);
            return response ?? { status: 200, message: "OK" };
        } catch (err) {
            console.error(`[ChromaRouter] ${upper} ${path}:`, err);
            return { status: 500, error: err?.message ?? String(err) };
        }
    }

    /** Intercept local fetch calls matching registered routes. */
    hijackFetch() {
        const targetWindow = typeof window === "undefined" ? null : window;
        if (!targetWindow || this.routes.length === 0 || typeof targetWindow.fetch !== "function") return;

        const sharedState = FETCH_HIJACKS.get(targetWindow);
        if (sharedState && targetWindow.fetch === sharedState.wrapper) {
            if (this._fetchState && this._fetchState !== sharedState) {
                this.dispose();
            }
            sharedState.routers.add(this);
            this._fetchState = sharedState;
            return;
        }

        this.dispose();
        const state = {
            window: targetWindow,
            originalFetch: targetWindow.fetch,
            wrapper: null,
            routers: new Set([this]),
        };
        const origin = targetWindow.location.origin;
        state.wrapper = async (input, init = {}) => {
            const url = typeof input === "string" ? input : input.url;
            const pathname = url.startsWith("http://") || url.startsWith("https://")
                ? new URL(url).pathname
                : new URL(url, origin).pathname;
            const method = (init.method || "GET").toUpperCase();

            for (const router of [...state.routers].reverse()) {
                if (router._hasApiRoutes && !pathname.startsWith(API_PREFIX)) continue;
                if (!router._matchPathname(pathname) || !METHOD_SET.has(method)) continue;

                let body = null;
                if (init.body) {
                    try {
                        body = typeof init.body === "string" ? JSON.parse(init.body) : init.body;
                    } catch {
                        body = init.body;
                    }
                }

                const headers = init.headers instanceof Headers
                    ? Object.fromEntries(init.headers.entries())
                    : init.headers ?? {};

                const customOp =
                    headers["X-Custom-Operation"] ??
                    headers["x-custom-operation"] ??
                    null;

                const result = await router.dispatch(method, url, body, customOp);
                return new Response(JSON.stringify(result), {
                    status: result.status || 200,
                    headers: { "Content-Type": "application/json" },
                });
            }

            if (!observingNativeApi && isLocalApi(new URL(url, origin), origin)) warnNativeApi();

            return state.originalFetch.call(targetWindow, input, init);
        };

        FETCH_HIJACKS.set(targetWindow, state);
        this._fetchState = state;
        targetWindow.fetch = state.wrapper;
        chromaRouterDebug("[ChromaRouter] fetch hijack active for local API routes.");
    }

    /** Remove this router from fetch interception and restore the wrapped fetch when possible. */
    dispose() {
        const state = this._fetchState;
        if (!state) return;

        this._fetchState = null;
        state.routers.delete(this);
        if (state.routers.size > 0) return;

        if (state.window.fetch === state.wrapper) {
            state.window.fetch = state.originalFetch;
        }
        if (FETCH_HIJACKS.get(state.window) === state) {
            FETCH_HIJACKS.delete(state.window);
        }
    }
}

/** @returns {ChromaRouter} */
export function createRouter() {
    return new ChromaRouter();
}

/**
 * Bootstrap router from routes-manifest.json and optionally hijack fetch.
 * @param {{ manifestUrl?: string, manifest?: object, hijackFetch?: boolean }} [options]
 */
export async function bootstrapRouter(options = {}) {
    const router = createRouter();
    const { manifestUrl = "./api/routes-manifest.json", hijackFetch: hijack = true } = options;

    let manifest = options.manifest;
    if (!manifest) {
        try {
            const res = await fetch(manifestUrl, { cache: "no-store" });
            if (res.ok) manifest = await res.json();
        } catch {
            /* no manifest — caller may register routes manually */
        }
    }

    if (manifest?.routes?.length) {
        await router.loadFromManifest(parseRoutesManifest(manifest));
    }

    if (hijack) router.hijackFetch();
    return router;
}

/** Chroma plugin contract — see chroma.plugin.json */
export const plugin = {
    name: "chroma-router",
    capabilities: ["routing", "fetch-intercept"],
    hooks: {
        bootstrap: bootstrapRouter,
    },
};

export default plugin;
