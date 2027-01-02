import type { FileEntry, Storage, TauriFsAdapter } from "../types.js";
interface FilesystemBackendOptions {
    basePath: string;
    adapter?: TauriFsAdapter;
}
export declare class FilesystemStorage implements Storage {
    private readonly basePath;
    private readonly adapter;
    constructor(options: FilesystemBackendOptions);
    static create(options: FilesystemBackendOptions): Promise<FilesystemStorage>;
    readFile(path: string): Promise<Uint8Array>;
    readText(path: string): Promise<string>;
    writeFile(path: string, data: string | Uint8Array): Promise<void>;
    delete(path: string): Promise<void>;
    exists(path: string): Promise<boolean>;
    list(path?: string): Promise<FileEntry[]>;
    mkdir(path: string): Promise<void>;
    rmdir(path: string, options?: {
        recursive?: boolean;
    }): Promise<void>;
    stat(path: string): Promise<FileEntry | null>;
    private ensureParentDirectories;
}
export declare function createFilesystemStorage(options: FilesystemBackendOptions): Promise<Storage>;
export {};
