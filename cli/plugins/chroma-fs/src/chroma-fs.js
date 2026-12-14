import { createFilesystemStorage } from "./backends/filesystem.js";
import { createIndexedDbStorage } from "./backends/indexeddb.js";
import { createPostMessageAdapter, hasTauriRuntime, isInIframe, } from "./bridge/post-message-adapter.js";
import { detectPlatform, loadConfig, mergeConfig, resolveBackend, } from "./config.js";
export class ChromaFs {
    storage;
    constructor(storage) {
        this.storage = storage;
    }
    static async create(options = {}) {
        const storage = await createChromaFsStorage(options);
        return new ChromaFs(storage);
    }
    readFile(path) {
        return this.storage.readFile(path);
    }
    readText(path) {
        return this.storage.readText(path);
    }
    writeFile(path, data) {
        return this.storage.writeFile(path, data);
    }
    delete(path) {
        return this.storage.delete(path);
    }
    exists(path) {
        return this.storage.exists(path);
    }
    list(path) {
        return this.storage.list(path);
    }
    mkdir(path) {
        return this.storage.mkdir(path);
    }
    rmdir(path, options) {
        return this.storage.rmdir(path, options);
    }
    stat(path) {
        return this.storage.stat(path);
    }
}
export async function createChromaFs(options = {}) {
    return ChromaFs.create(options);
}
async function createChromaFsStorage(options) {
    const config = await resolveChromaFsConfig(options);
    const platform = detectPlatform();
    const backend = resolveBackend(config, platform);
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
async function resolveChromaFsConfig(options) {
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
