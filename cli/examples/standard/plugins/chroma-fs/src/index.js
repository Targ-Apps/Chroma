import { createFilesystemStorage } from "./backends/filesystem.js";
import { createIndexedDbStorage } from "./backends/indexeddb.js";
import { createRemoteStorage } from "./backends/remote.js";
import { createPostMessageAdapter, hasTauriRuntime, isInIframe, } from "./bridge/post-message-adapter.js";
import { ChromaFs, createChromaFs } from "./chroma-fs.js";
import { detectPlatform, loadConfig, mergeConfig, parseConfig, resolveBackend, } from "./config.js";
/** Chroma plugin contract — see chroma.plugin.json */
export async function bootstrapFs() {
    return createStorage({ configPath: "./chroma-fs.json" });
}
export async function createStorage(options = {}) {
    const config = await resolveConfig(options);
    const platform = detectPlatform();
    const backend = resolveBackend(config, platform);
    if (backend === "remote" && !options.adapter) {
        const remote = config.storage.remote;
        if (!remote) {
            throw new Error('Remote backend needs storage.remote ({ baseUrl, tenant, db }).');
        }
        if (!options.remote?.apiKey) {
            throw new Error("Remote backend needs the key at run time: createStorage({ remote: { apiKey } }). Never put it in chroma-fs.json.");
        }
        return createRemoteStorage({ ...remote, ...options.remote });
    }
    if (options.adapter) {
        return createFilesystemStorage({
            basePath: config.storage.basePath ?? "./data",
            adapter: options.adapter,
        });
    }
    if (backend === "filesystem") {
        if (isInIframe()) {
            return createFilesystemStorage({
                basePath: config.storage.basePath ?? "./data",
                adapter: createPostMessageAdapter(),
            });
        }
        if (hasTauriRuntime() && !isInIframe()) {
            return createFilesystemStorage({
                basePath: config.storage.basePath ?? "./data",
            });
        }
        throw new Error("Filesystem backend requires Chroma Desktop (postMessage bridge) or a Tauri host with @tauri-apps/plugin-fs.");
    }
    return createIndexedDbStorage({
        dbName: config.storage.indexedDb?.dbName ?? "chroma-fs",
        storeName: config.storage.indexedDb?.storeName ?? "files",
    });
}
async function resolveConfig(options) {
    if (options.configPath) {
        const loaded = await loadConfig(options.configPath);
        return options.config
            ? mergeConfig({ storage: { ...loaded.storage, ...options.config.storage } })
            : loaded;
    }
    if (options.config) {
        return mergeConfig(options.config);
    }
    try {
        return await loadConfig("chroma-fs.json");
    }
    catch {
        return mergeConfig();
    }
}
export { createFilesystemStorage, FilesystemStorage, } from "./backends/filesystem.js";
export { createIndexedDbStorage, IndexedDbStorage } from "./backends/indexeddb.js";
export { createRemoteStorage, RemoteStorage, documentId } from "./backends/remote.js";
export { createPostMessageAdapter, hasTauriRuntime, isInIframe, } from "./bridge/post-message-adapter.js";
export { ChromaFs, createChromaFs } from "./chroma-fs.js";
export { createDefaultTauriFsAdapter } from "./tauri/fs-wrapper.js";
export { defaultConfig, detectPlatform, loadConfig, mergeConfig, parseConfig, resolveBackend, } from "./config.js";
export { baseName, childPath, directoryPrefix, isDirectChild, joinPath, normalizePath, parentPath, stripLeadingSlash, stripTrailingSlash, toBytes, toText, } from "./path.js";
