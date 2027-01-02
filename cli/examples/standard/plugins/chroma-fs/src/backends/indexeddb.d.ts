import type { FileEntry, Storage } from "../types.js";
interface IndexedDbBackendOptions {
    dbName: string;
    storeName: string;
}
export declare class IndexedDbStorage implements Storage {
    private readonly dbName;
    private readonly storeName;
    private dbPromise;
    constructor(options: IndexedDbBackendOptions);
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
    get databaseName(): string;
    close(): Promise<void>;
    private toEntry;
    private ensureParentDirectories;
    private openDb;
    private withStore;
    private getRecord;
    private putRecord;
    private deleteRecord;
    private getAllRecords;
}
export declare function createIndexedDbStorage(options: IndexedDbBackendOptions): Storage;
export {};
