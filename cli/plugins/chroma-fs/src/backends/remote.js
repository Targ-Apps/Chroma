/**
 * Remote backend: files stored as JSON documents in a Targ-Reptor v2 database (or any service with the same document
 * contract), through plain `fetch`. Nothing to install, works in a browser.
 *
 * Contract used (all under `{baseUrl}/v2/t/{tenant}/db/{db}`):
 *   PUT    /docs/{id}   body = the document            -> 200/201
 *   GET    /docs/{id}                                  -> 200 { id, body } | 404
 *   DELETE /docs/{id}                                  -> 200 | 404
 *   POST   /bulk        { ops: [{ op: "put", id, body } | { op: "delete", id }] }
 *   POST   /search      { filters: { ns, parent }, limit, page } -> { hits: [{ id, body }], total }
 *
 * A file is one document `{ path, name, kind, parent, ns, size, updatedAt, text | data(base64) }`. A document without
 * `kind` is a file with `text`, which is what apps that talked to the database directly already wrote.
 *
 * Authentication is `Authorization: Bearer <key>`. Use a key limited to the tenant (never the administration key: anything
 * in a browser can be read by whoever opens the page). The key is held in a private field and never put in an error message,
 * and it is refused over plain `http:` unless the host is this machine (or `allowInsecure` is set).
 *
 * Errors carry `status` and `code`: 401/403 `unauthorized` (never retried), 429 `rate_limited` (retried after
 * `Retry-After`), 413 `too_large`, 5xx and network failures `unavailable` (retried), timeouts `timeout`.
 */
import { childPath, normalizePath, parentPath, toBytes } from "../path.js";

const ID_SAFE = /[A-Za-z0-9._@=+-]/;
const BULK_CHUNK = 500;
const SEARCH_PAGE = 1000;
const MAX_RETRY_WAIT_MS = 5000;

/** Document id of a path: `/` becomes `:`, every other unusual character (and `~`, `:`) becomes `~` + hex of its bytes. */
export function documentId(path, namespace = "") {
    const encode = (text) => {
        let out = "";
        for (const char of text) {
            if (ID_SAFE.test(char)) out += char;
            else for (const byte of new TextEncoder().encode(char)) out += `~${byte.toString(16).padStart(2, "0")}`;
        }
        return out;
    };
    const body = normalizePath(path).split("/").map(encode).join(":");
    return namespace ? `${encode(namespace)}::${body}` : body;
}

function toBase64(bytes) {
    let binary = "";
    for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(binary);
}
function fromBase64(text) {
    const binary = atob(text);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
    return bytes;
}

const STATUS_CODE = { 401: "unauthorized", 403: "unauthorized", 404: "not_found", 413: "too_large", 429: "rate_limited" };

function failure(status, verb, detail) {
    const code = STATUS_CODE[status] ?? (status >= 500 ? "unavailable" : "failed");
    const reason = code === "unauthorized" ? "the credentials were rejected" : code === "too_large" ? "the document is larger than the server accepts" : code === "rate_limited" ? "rate limited" : detail || "unexpected answer";
    const error = new Error(`Remote storage ${verb} failed (${status}): ${reason}`);
    error.status = status;
    error.code = code;
    return error;
}

const isLocalHost = (host) => host === "localhost" || host === "127.0.0.1" || host === "[::1]" || host.endsWith(".localhost");

export class RemoteStorage {
    #apiKey;
    #fetch;
    #root;
    #namespace;
    #timeoutMs;
    #retries;
    #knownDirectories = new Set([""]);

    constructor(options) {
        const { baseUrl, tenant, db, apiKey, namespace = "", fetch: fetchImpl, timeoutMs = 8000, retries = 2, allowInsecure = false } = options ?? {};
        if (!baseUrl || !tenant || !db) throw new Error("Remote storage needs baseUrl, tenant and db.");
        if (!apiKey) throw new Error("Remote storage needs an apiKey (pass it at run time; do not store it in chroma-fs.json).");
        let url;
        try {
            url = new URL(baseUrl);
        } catch {
            throw new Error("Remote storage baseUrl is not a valid URL.");
        }
        if (url.protocol !== "https:" && !(url.protocol === "http:" && (isLocalHost(url.hostname) || allowInsecure))) {
            throw new Error("Remote storage refuses to send its key over plain http: use https (or set allowInsecure for a trusted network).");
        }
        this.#apiKey = apiKey;
        this.#fetch = fetchImpl ?? ((...args) => globalThis.fetch(...args));
        this.#root = `${url.origin}${url.pathname.replace(/\/+$/, "")}/v2/t/${encodeURIComponent(tenant)}/db/${encodeURIComponent(db)}`;
        this.#namespace = namespace;
        this.#timeoutMs = timeoutMs;
        this.#retries = retries;
    }

    toJSON() {
        return { backend: "remote", root: this.#root, namespace: this.#namespace }; // never the key
    }

    async #request(method, path, body, verb) {
        const key = typeof this.#apiKey === "function" ? await this.#apiKey() : this.#apiKey;
        let attempt = 0;
        for (;;) {
            const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
            const timer = controller ? setTimeout(() => controller.abort(), this.#timeoutMs) : null;
            let response;
            try {
                response = await this.#fetch(`${this.#root}${path}`, {
                    method,
                    headers: { authorization: `Bearer ${key}`, ...(body === undefined ? {} : { "content-type": "application/json" }) },
                    body: body === undefined ? undefined : JSON.stringify(body),
                    signal: controller?.signal,
                    cache: "no-store",
                });
            } catch (error) {
                if (timer) clearTimeout(timer);
                const timedOut = controller?.signal.aborted;
                if (attempt < this.#retries) {
                    attempt += 1;
                    await sleep(Math.min(200 * 2 ** attempt, MAX_RETRY_WAIT_MS));
                    continue;
                }
                const failed = new Error(timedOut ? `Remote storage ${verb} timed out after ${this.#timeoutMs} ms` : `Remote storage ${verb} could not reach the server`);
                failed.code = timedOut ? "timeout" : "unavailable";
                throw failed;
            }
            if (timer) clearTimeout(timer);
            const retryable = response.status === 429 || response.status === 502 || response.status === 503 || response.status === 504;
            if (retryable && attempt < this.#retries) {
                attempt += 1;
                const asked = Number(response.headers?.get?.("retry-after"));
                await sleep(Number.isFinite(asked) && asked > 0 ? Math.min(asked * 1000, MAX_RETRY_WAIT_MS) : Math.min(200 * 2 ** attempt, MAX_RETRY_WAIT_MS));
                continue;
            }
            return response;
        }
    }

    async #json(response) {
        try {
            return await response.json();
        } catch {
            return null;
        }
    }

    async #detail(response) {
        const body = await this.#json(response);
        const code = body?.error?.code ?? body?.code ?? (typeof body?.error === "string" ? body.error : "");
        return typeof code === "string" ? code.slice(0, 60) : "";
    }

    /** The document of `path`, or `null`. */
    async #get(path, verb = "read") {
        const response = await this.#request("GET", `/docs/${encodeURIComponent(documentId(path, this.#namespace))}`, undefined, verb);
        if (response.status === 404) return null;
        if (!response.ok) throw failure(response.status, verb, await this.#detail(response));
        const doc = (await this.#json(response))?.body;
        return doc ? { ...doc, kind: doc.kind ?? "file" } : null;
    }

    #directoryDoc(path) {
        return { path, name: path.split("/").pop() ?? path, kind: "directory", parent: `/${parentPath(path)}`, ns: this.#namespace || "-", updatedAt: new Date().toISOString() };
    }

    async #bulk(ops, verb) {
        for (let i = 0; i < ops.length; i += BULK_CHUNK) {
            const response = await this.#request("POST", "/bulk", { ops: ops.slice(i, i + BULK_CHUNK) }, verb);
            if (!response.ok) throw failure(response.status, verb, await this.#detail(response));
        }
    }

    /** Documents directly inside `directory`. */
    async #children(directory, verb = "list") {
        const hits = [];
        for (let page = 0; ; page += 1) {
            const response = await this.#request("POST", "/search", { filters: { ns: this.#namespace || "-", parent: `/${directory}` }, limit: SEARCH_PAGE, page }, verb);
            if (!response.ok) throw failure(response.status, verb, await this.#detail(response));
            const batch = (await this.#json(response))?.hits ?? [];
            hits.push(...batch);
            if (batch.length < SEARCH_PAGE) return hits;
        }
    }

    #entry(doc) {
        const modifiedAt = Date.parse(doc.updatedAt);
        return {
            name: doc.name ?? doc.path.split("/").pop(),
            path: doc.path,
            kind: doc.kind,
            ...(doc.kind === "file" ? { size: doc.size ?? (typeof doc.text === "string" ? new TextEncoder().encode(doc.text).length : 0) } : {}),
            ...(Number.isFinite(modifiedAt) ? { modifiedAt } : {}),
        };
    }

    async readFile(path) {
        const normalized = normalizePath(path);
        const doc = await this.#get(normalized);
        if (!doc || doc.kind !== "file") throw new Error(`File not found: ${normalized}`);
        return typeof doc.data === "string" ? fromBase64(doc.data) : new TextEncoder().encode(doc.text ?? "");
    }

    async readText(path) {
        const normalized = normalizePath(path);
        const doc = await this.#get(normalized);
        if (!doc || doc.kind !== "file") throw new Error(`File not found: ${normalized}`);
        return typeof doc.data === "string" ? new TextDecoder().decode(fromBase64(doc.data)) : (doc.text ?? "");
    }

    async writeFile(path, data) {
        const normalized = normalizePath(path);
        if (!normalized) throw new Error("Cannot write the root directory.");
        const existing = await this.#get(normalized, "write");
        if (existing?.kind === "directory") throw new Error(`Path already exists as a directory: ${normalized}`);
        const ops = [];
        const parent = parentPath(normalized);
        if (!this.#knownDirectories.has(parent)) {
            const found = await this.#get(parent, "write");
            if (found?.kind === "file") throw new Error(`Path already exists as a file: ${parent}`);
            if (found) this.#knownDirectories.add(parent);
            else {
                const chain = [];
                for (let dir = parent; dir && !this.#knownDirectories.has(dir); dir = parentPath(dir)) chain.unshift(dir);
                for (const dir of chain) ops.push({ op: "put", id: documentId(dir, this.#namespace), body: this.#directoryDoc(dir) });
                chain.forEach((dir) => this.#knownDirectories.add(dir));
            }
        }
        const bytes = typeof data === "string" ? null : toBytes(data);
        const body = {
            path: normalized,
            name: normalized.split("/").pop(),
            kind: "file",
            parent: `/${parent}`,
            ns: this.#namespace || "-",
            size: bytes ? bytes.length : new TextEncoder().encode(data).length,
            updatedAt: new Date().toISOString(),
            ...(bytes ? { data: toBase64(bytes), encoding: "base64" } : { text: data, encoding: "utf8" }),
        };
        if (ops.length === 0) {
            const response = await this.#request("PUT", `/docs/${encodeURIComponent(documentId(normalized, this.#namespace))}`, body, "write");
            if (!response.ok) throw failure(response.status, "write", await this.#detail(response));
            return;
        }
        ops.push({ op: "put", id: documentId(normalized, this.#namespace), body });
        await this.#bulk(ops, "write");
    }

    async exists(path) {
        const normalized = normalizePath(path);
        return normalized === "" || (await this.#get(normalized, "exists")) !== null;
    }

    async stat(path) {
        const normalized = normalizePath(path);
        if (normalized === "") return { name: "", path: "", kind: "directory" };
        const doc = await this.#get(normalized, "stat");
        return doc ? this.#entry(doc) : null;
    }

    async list(path = "") {
        const normalized = normalizePath(path);
        if (normalized) {
            const doc = await this.#get(normalized, "list");
            if (!doc) throw new Error(`Directory not found: ${normalized}`);
            if (doc.kind !== "directory") throw new Error(`Not a directory: ${normalized}`);
        }
        const hits = await this.#children(normalized);
        return hits
            .map((hit) => ({ ...hit.body, kind: hit.body.kind ?? "file" }))
            .map((doc) => ({ ...this.#entry(doc), path: childPath(normalized, doc.name ?? doc.path.split("/").pop()) }))
            .sort((a, b) => a.name.localeCompare(b.name));
    }

    async mkdir(path) {
        const normalized = normalizePath(path);
        if (!normalized) throw new Error("Cannot create the root directory.");
        const existing = await this.#get(normalized, "mkdir");
        if (existing?.kind === "file") throw new Error(`Path already exists as a file: ${normalized}`);
        if (existing) return;
        const ops = [];
        for (let dir = normalized; dir && !this.#knownDirectories.has(dir); dir = parentPath(dir)) ops.unshift({ op: "put", id: documentId(dir, this.#namespace), body: this.#directoryDoc(dir) });
        await this.#bulk(ops, "mkdir");
        for (let dir = normalized; dir; dir = parentPath(dir)) this.#knownDirectories.add(dir);
    }

    async delete(path) {
        const normalized = normalizePath(path);
        const doc = await this.#get(normalized, "delete");
        if (!doc) return;
        if (doc.kind === "directory" && (await this.#children(normalized, "delete")).length > 0) throw new Error(`Directory not empty: ${normalized}`);
        await this.#bulk([{ op: "delete", id: documentId(normalized, this.#namespace) }], "delete");
        this.#knownDirectories.delete(normalized);
    }

    async rmdir(path, options) {
        const normalized = normalizePath(path);
        const doc = await this.#get(normalized, "rmdir");
        if (!doc) return;
        if (doc.kind !== "directory") throw new Error(`Not a directory: ${normalized}`);
        const ids = [documentId(normalized, this.#namespace)];
        const pending = [normalized];
        while (pending.length) {
            const dir = pending.pop();
            for (const hit of await this.#children(dir, "rmdir")) {
                if (!options?.recursive) throw new Error(`Directory not empty: ${normalized}`);
                ids.push(hit.id);
                if (hit.body?.kind === "directory") pending.push(hit.body.path);
            }
        }
        await this.#bulk(ids.map((id) => ({ op: "delete", id })), "rmdir");
        for (const known of [...this.#knownDirectories]) if (known === normalized || known.startsWith(`${normalized}/`)) this.#knownDirectories.delete(known);
    }
}

function sleep(ms) {
    return new Promise((resolve) => globalThis.setTimeout(resolve, ms));
}

/**
 * @param {{ baseUrl: string, tenant: string, db: string, apiKey: string | (() => string | Promise<string>), namespace?: string,
 *           fetch?: typeof fetch, timeoutMs?: number, retries?: number, allowInsecure?: boolean }} options
 */
export async function createRemoteStorage(options) {
    return new RemoteStorage(options);
}
