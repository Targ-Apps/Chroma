import type { CreateStorageOptions, Storage } from "./types.js";
/** Chroma plugin contract — see chroma.plugin.json */
export declare function bootstrapFs(): Promise<Storage>;
export declare function createStorage(options?: CreateStorageOptions): Promise<Storage>;
export { createFilesystemStorage, FilesystemStorage, } from "./backends/filesystem.js";
export { createIndexedDbStorage, IndexedDbStorage } from "./backends/indexeddb.js";
export { createRemoteStorage, RemoteStorage, documentId } from "./backends/remote.js";
export type { RemoteStorageOptions, RemoteErrorCode } from "./backends/remote.js";
export { createPostMessageAdapter, hasTauriRuntime, isInIframe, } from "./bridge/post-message-adapter.js";
export { ChromaFs, createChromaFs } from "./chroma-fs.js";
export { createDefaultTauriFsAdapter } from "./tauri/fs-wrapper.js";
export { defaultConfig, detectPlatform, loadConfig, mergeConfig, parseConfig, resolveBackend, } from "./config.js";
export { baseName, childPath, directoryPrefix, isDirectChild, joinPath, normalizePath, parentPath, stripLeadingSlash, stripTrailingSlash, toBytes, toText, } from "./path.js";
export type { ChromaFsConfig, CreateStorageOptions, FileEntry, FileKind, IndexedDbSettings, PlatformKind, RemoteSettings, RemoveOptions, Storage, StorageBackendType, StorageSettings, TauriDirEntry, TauriFileStat, TauriFsAdapter, } from "./types.js";
