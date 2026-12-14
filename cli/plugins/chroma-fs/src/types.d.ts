export type StorageBackendType = "indexeddb" | "filesystem" | "remote";
export type PlatformKind = "static" | "desktop";
export interface IndexedDbSettings {
    dbName?: string;
    storeName?: string;
}
/** Where the `remote` backend stores files. The API key is NOT part of the configuration file: pass it to `createStorage`. */
export interface RemoteSettings {
    baseUrl: string;
    tenant: string;
    db: string;
    namespace?: string;
    allowInsecure?: boolean;
}
export interface StorageSettings {
    backend?: StorageBackendType;
    basePath?: string;
    indexedDb?: IndexedDbSettings;
    remote?: RemoteSettings;
}
export interface ChromaFsConfig {
    storage: StorageSettings;
}
export type FileKind = "file" | "directory";
export interface FileEntry {
    name: string;
    path: string;
    kind: FileKind;
    size?: number;
    modifiedAt?: number;
}
export interface RemoveOptions {
    recursive?: boolean;
}
export interface Storage {
    readFile(path: string): Promise<Uint8Array>;
    readText(path: string): Promise<string>;
    writeFile(path: string, data: string | Uint8Array): Promise<void>;
    delete(path: string): Promise<void>;
    exists(path: string): Promise<boolean>;
    list(path?: string): Promise<FileEntry[]>;
    mkdir(path: string): Promise<void>;
    rmdir(path: string, options?: RemoveOptions): Promise<void>;
    stat(path: string): Promise<FileEntry | null>;
}
export interface TauriDirEntry {
    name: string;
    isDirectory: boolean;
    isFile: boolean;
}
export interface TauriFileStat {
    isDirectory: boolean;
    isFile: boolean;
    size: number;
    mtime?: number | null;
}
export interface TauriFsAdapter {
    readFile(path: string): Promise<Uint8Array>;
    readTextFile(path: string): Promise<string>;
    writeFile(path: string, data: Uint8Array): Promise<void>;
    writeTextFile(path: string, data: string): Promise<void>;
    remove(path: string, options?: RemoveOptions): Promise<void>;
    exists(path: string): Promise<boolean>;
    readDir(path: string): Promise<TauriDirEntry[]>;
    mkdir(path: string, options?: {
        recursive?: boolean;
    }): Promise<void>;
    stat(path: string): Promise<TauriFileStat | null>;
}
export interface CreateStorageOptions {
    config?: Partial<ChromaFsConfig>;
    configPath?: string;
    adapter?: TauriFsAdapter;
    /** Credentials and transport of the `remote` backend (the key never comes from `chroma-fs.json`). */
    remote?: {
        apiKey: string | (() => string | Promise<string>);
        fetch?: typeof fetch;
        timeoutMs?: number;
        retries?: number;
    };
}
