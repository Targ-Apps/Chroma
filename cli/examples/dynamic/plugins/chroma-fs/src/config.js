import { hostWindow } from "./host.js";
import { isInIframe } from "./bridge/post-message-adapter.js";
const DEFAULT_BASE_PATH = "./data";
const DEFAULT_DB_NAME = "chroma-fs";
const DEFAULT_STORE_NAME = "files";
const DEFAULT_CONFIG = {
    storage: {
        basePath: DEFAULT_BASE_PATH,
        indexedDb: {
            dbName: DEFAULT_DB_NAME,
            storeName: DEFAULT_STORE_NAME,
        },
    },
};
export function mergeConfig(partial) {
    const storagePartial = partial?.storage;
    return {
        storage: {
            basePath: typeof storagePartial?.basePath === "string"
                ? storagePartial.basePath
                : DEFAULT_BASE_PATH,
            ...(storagePartial?.backend ? { backend: storagePartial.backend } : {}),
            ...(storagePartial?.remote ? { remote: storagePartial.remote } : {}),
            indexedDb: {
                dbName: storagePartial?.indexedDb?.dbName ??
                    DEFAULT_CONFIG.storage.indexedDb?.dbName ??
                    "chroma-fs",
                storeName: storagePartial?.indexedDb?.storeName ??
                    DEFAULT_CONFIG.storage.indexedDb?.storeName ??
                    "files",
            },
        },
    };
}
export function parseConfig(raw) {
    if (!raw || typeof raw !== "object") {
        throw new Error("Invalid Chroma-Fs config: expected a JSON object.");
    }
    const candidate = raw;
    const storage = candidate.storage;
    if (!storage || typeof storage !== "object") {
        throw new Error("Invalid Chroma-Fs config: missing storage section.");
    }
    const storageRecord = storage;
    const backend = storageRecord.backend;
    if (backend !== undefined &&
        backend !== "indexeddb" &&
        backend !== "filesystem" &&
        backend !== "remote") {
        throw new Error('Invalid Chroma-Fs config: storage.backend must be "indexeddb", "filesystem" or "remote".');
    }
    const remote = parseRemote(storageRecord.remote, backend === "remote");
    const indexedDb = storageRecord.indexedDb;
    if (indexedDb !== undefined && typeof indexedDb !== "object") {
        throw new Error("Invalid Chroma-Fs config: storage.indexedDb must be an object.");
    }
    const indexedDbRecord = indexedDb && typeof indexedDb === "object"
        ? indexedDb
        : null;
    const parsedIndexedDb = indexedDbRecord
        ? {
            ...(typeof indexedDbRecord.dbName === "string"
                ? { dbName: indexedDbRecord.dbName }
                : {}),
            ...(typeof indexedDbRecord.storeName === "string"
                ? { storeName: indexedDbRecord.storeName }
                : {}),
        }
        : DEFAULT_CONFIG.storage.indexedDb;
    return mergeConfig({
        storage: {
            ...(backend ? { backend: backend } : {}),
            ...(typeof storageRecord.basePath === "string"
                ? { basePath: storageRecord.basePath }
                : {}),
            ...(parsedIndexedDb ? { indexedDb: parsedIndexedDb } : {}),
            ...(remote ? { remote } : {}),
        },
    });
}
const REMOTE_FIELDS = ["baseUrl", "tenant", "db", "namespace", "allowInsecure"];
function parseRemote(raw, required) {
    if (raw === undefined) {
        if (required) {
            throw new Error('Invalid Chroma-Fs config: storage.backend "remote" needs a storage.remote section with baseUrl, tenant and db.');
        }
        return undefined;
    }
    if (!raw || typeof raw !== "object") {
        throw new Error("Invalid Chroma-Fs config: storage.remote must be an object.");
    }
    for (const key of Object.keys(raw)) {
        if (/key|secret|token|password/i.test(key)) {
            throw new Error(`Invalid Chroma-Fs config: storage.remote.${key} must not be in the configuration file (it is public). Pass the key to createStorage({ remote: { apiKey } }).`);
        }
        if (!REMOTE_FIELDS.includes(key)) {
            throw new Error(`Invalid Chroma-Fs config: unknown storage.remote.${key}.`);
        }
    }
    for (const key of ["baseUrl", "tenant", "db"]) {
        if (typeof raw[key] !== "string" || raw[key] === "") {
            throw new Error(`Invalid Chroma-Fs config: storage.remote.${key} must be a non-empty string.`);
        }
    }
    return {
        baseUrl: raw.baseUrl,
        tenant: raw.tenant,
        db: raw.db,
        ...(typeof raw.namespace === "string" ? { namespace: raw.namespace } : {}),
        ...(raw.allowInsecure === true ? { allowInsecure: true } : {}),
    };
}
export async function loadConfig(configPath = "chroma-fs.json") {
    const response = await fetch(configPath, { cache: "no-store" });
    if (!response.ok) {
        throw new Error(`Unable to load Chroma-Fs config from ${configPath}.`);
    }
    const raw = (await response.json());
    return parseConfig(raw);
}
export function detectPlatform() {
    const globals = hostWindow();
    if (!globals) {
        return "static";
    }
    if (globals.__TAURI__ || globals.__TAURI_INTERNALS__) {
        return "desktop";
    }
    // Chroma Desktop hosts apps in a cross-origin iframe without Tauri globals.
    if (isInIframe()) {
        return "desktop";
    }
    return "static";
}
export function resolveBackend(config, platform) {
    if (config.storage.backend) {
        return config.storage.backend;
    }
    return platform === "desktop" ? "filesystem" : "indexeddb";
}
export function defaultConfig() {
    return mergeConfig();
}
