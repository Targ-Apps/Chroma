import { normalizePath } from "../path.js";
function resolveRelativePath(basePath, path) {
    assertRelativePath(path);
    const normalizedBase = normalizePath(basePath.replace(/^\.\//, ""));
    const normalizedPath = normalizePath(path);
    return normalizedBase
        ? normalizedPath
            ? `${normalizedBase}/${normalizedPath}`
            : normalizedBase
        : normalizedPath;
}
function assertRelativePath(path) {
    const normalizedSeparators = path.trim().replace(/\\/g, "/");
    if (normalizedSeparators.startsWith("/") ||
        /^[a-z]:/i.test(normalizedSeparators) ||
        normalizedSeparators.split("/").includes("..")) {
        throw new Error("Path escapes the app data directory.");
    }
}
async function loadTauriFs() {
    try {
        return await import("@tauri-apps/plugin-fs");
    }
    catch {
        throw new Error("Filesystem backend requires @tauri-apps/plugin-fs. Install it in the host app and enable the fs plugin in Tauri.");
    }
}
/**
 * Adapter over `@tauri-apps/plugin-fs`, scoped to `AppLocalData/<basePath>`.
 * @param {string} [basePath]
 * @param {{ plugin?: object }} [options] `plugin`: the already-imported `@tauri-apps/plugin-fs` module. By default it is
 *   imported at run time, which the Tauri WebView (or your import map) must be able to resolve.
 */
export async function createDefaultTauriFsAdapter(basePath = "./data", options = {}) {
    const fs = options.plugin ?? (await loadTauriFs());
    const scope = { baseDir: fs.BaseDirectory.AppLocalData };
    const resolve = (path) => resolveRelativePath(basePath, path);
    return {
        async readFile(path) {
            return fs.readFile(resolve(path), scope);
        },
        async readTextFile(path) {
            return fs.readTextFile(resolve(path), scope);
        },
        async writeFile(path, data) {
            await fs.writeFile(resolve(path), data, scope);
        },
        async writeTextFile(path, data) {
            await fs.writeTextFile(resolve(path), data, scope);
        },
        async remove(path, removeOptions) {
            await fs.remove(resolve(path), {
                ...scope,
                recursive: removeOptions?.recursive ?? false,
            });
        },
        async exists(path) {
            return fs.exists(resolve(path), scope);
        },
        async readDir(path) {
            const entries = await fs.readDir(resolve(path), scope);
            return entries.map((entry) => mapDirEntry(entry));
        },
        async mkdir(path, mkdirOptions) {
            await fs.mkdir(resolve(path), {
                ...scope,
                recursive: mkdirOptions?.recursive ?? false,
            });
        },
        async stat(path) {
            try {
                const stat = await fs.stat(resolve(path), scope);
                return mapStat(stat);
            }
            catch {
                return null;
            }
        },
    };
}
function mapDirEntry(entry) {
    return {
        name: entry.name,
        isDirectory: entry.isDirectory,
        isFile: entry.isFile,
    };
}
function mapStat(stat) {
    return {
        isDirectory: stat.isDirectory,
        isFile: stat.isFile,
        size: stat.size,
        mtime: stat.mtime ? stat.mtime.getTime() : null,
    };
}
