import type { Storage } from "../types.js";
export interface RemoteStorageOptions {
    /** Origin (and optional path prefix) of the server, e.g. `https://reptor.example.com`. */
    baseUrl: string;
    tenant: string;
    db: string;
    /** Key limited to the tenant; a function is called on every request (rotation, short-lived tokens). Never an administration key. */
    apiKey: string | (() => string | Promise<string>);
    /** Several apps can share one database: each namespace sees only its own files. */
    namespace?: string;
    /** Replaces the global `fetch` (tests, custom transports). */
    fetch?: typeof fetch;
    /** Per request, default 8000. */
    timeoutMs?: number;
    /** Extra attempts after a network failure, 429 or 502/503/504, default 2. */
    retries?: number;
    /** Allow `http:` to a host that is not this machine (default false). */
    allowInsecure?: boolean;
}
export type RemoteErrorCode = "unauthorized" | "rate_limited" | "too_large" | "unavailable" | "timeout" | "failed";
export declare function documentId(path: string, namespace?: string): string;
export declare class RemoteStorage implements Storage {
    constructor(options: RemoteStorageOptions);
    toJSON(): { backend: "remote"; root: string; namespace: string };
    readFile(path: string): Promise<Uint8Array>;
    readText(path: string): Promise<string>;
    writeFile(path: string, data: string | Uint8Array): Promise<void>;
    delete(path: string): Promise<void>;
    exists(path: string): Promise<boolean>;
    list(path?: string): Promise<import("../types.js").FileEntry[]>;
    mkdir(path: string): Promise<void>;
    rmdir(path: string, options?: import("../types.js").RemoveOptions): Promise<void>;
    stat(path: string): Promise<import("../types.js").FileEntry | null>;
}
export declare function createRemoteStorage(options: RemoteStorageOptions): Promise<RemoteStorage>;
