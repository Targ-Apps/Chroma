import type { CreateStorageOptions, FileEntry, RemoveOptions, Storage } from "./types.js";
export declare class ChromaFs implements Storage {
    private readonly storage;
    constructor(storage: Storage);
    static create(options?: CreateStorageOptions): Promise<ChromaFs>;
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
export declare function createChromaFs(options?: CreateStorageOptions): Promise<ChromaFs>;
