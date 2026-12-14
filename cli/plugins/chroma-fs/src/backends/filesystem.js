import { childPath, normalizePath, parentPath, toBytes, } from "../path.js";
export class FilesystemStorage {
    basePath;
    adapter;
    constructor(options) {
        this.basePath = options.basePath;
        this.adapter = options.adapter;
    }
    static async create(options) {
        const { createDefaultTauriFsAdapter } = await import("../tauri/fs-wrapper.js");
        const adapter = options.adapter ?? (await createDefaultTauriFsAdapter(options.basePath));
        return new FilesystemStorage({
            ...options,
            adapter,
        });
    }
    async readFile(path) {
        const normalizedPath = normalizePath(path);
        if (!(await this.adapter.exists(normalizedPath))) {
            throw new Error(`File not found: ${normalizedPath}`);
        }
        return this.adapter.readFile(normalizedPath);
    }
    async readText(path) {
        const normalizedPath = normalizePath(path);
        if (!(await this.adapter.exists(normalizedPath))) {
            throw new Error(`File not found: ${normalizedPath}`);
        }
        return this.adapter.readTextFile(normalizedPath);
    }
    async writeFile(path, data) {
        const normalizedPath = normalizePath(path);
        await this.ensureParentDirectories(normalizedPath);
        if (typeof data === "string") {
            await this.adapter.writeTextFile(normalizedPath, data);
            return;
        }
        await this.adapter.writeFile(normalizedPath, toBytes(data));
    }
    async delete(path) {
        const normalizedPath = normalizePath(path);
        if (!(await this.adapter.exists(normalizedPath))) {
            return;
        }
        const stat = await this.adapter.stat(normalizedPath);
        if (stat?.isDirectory) {
            const children = await this.list(normalizedPath);
            if (children.length > 0) {
                throw new Error(`Directory not empty: ${normalizedPath}`);
            }
        }
        await this.adapter.remove(normalizedPath);
    }
    async exists(path) {
        return this.adapter.exists(normalizePath(path));
    }
    async list(path = "") {
        const normalizedPath = normalizePath(path);
        const entries = await this.adapter.readDir(normalizedPath);
        return entries
            .map((entry) => ({
            name: entry.name,
            path: childPath(normalizedPath, entry.name),
            kind: entry.isDirectory ? "directory" : "file",
        }))
            .sort((left, right) => left.name.localeCompare(right.name));
    }
    async mkdir(path) {
        const normalizedPath = normalizePath(path);
        if (!normalizedPath) {
            throw new Error("Cannot create the root directory.");
        }
        if (await this.adapter.exists(normalizedPath)) {
            const stat = await this.adapter.stat(normalizedPath);
            if (stat?.isFile) {
                throw new Error(`Path already exists as a file: ${normalizedPath}`);
            }
            return;
        }
        await this.adapter.mkdir(normalizedPath, { recursive: true });
    }
    async rmdir(path, options) {
        const normalizedPath = normalizePath(path);
        if (!(await this.adapter.exists(normalizedPath))) {
            return;
        }
        const stat = await this.adapter.stat(normalizedPath);
        if (!stat?.isDirectory) {
            throw new Error(`Not a directory: ${normalizedPath}`);
        }
        await this.adapter.remove(normalizedPath, {
            recursive: options?.recursive ?? false,
        });
    }
    async stat(path) {
        const normalizedPath = normalizePath(path);
        const stat = await this.adapter.stat(normalizedPath);
        if (!stat) {
            return null;
        }
        return {
            name: normalizedPath.split("/").pop() ?? normalizedPath,
            path: normalizedPath,
            kind: stat.isDirectory ? "directory" : "file",
            ...(stat.isFile ? { size: stat.size } : {}),
            ...(stat.mtime != null ? { modifiedAt: stat.mtime } : {}),
        };
    }
    async ensureParentDirectories(path) {
        const parent = parentPath(path);
        if (!parent || (await this.adapter.exists(parent))) {
            return;
        }
        await this.adapter.mkdir(parent, { recursive: true });
    }
}
export async function createFilesystemStorage(options) {
    return FilesystemStorage.create(options);
}
