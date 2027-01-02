import type { TauriFsAdapter } from "../types.js";
export interface TauriFsAdapterOptions {
    /** The imported `@tauri-apps/plugin-fs` module; when omitted it is imported at run time. */
    plugin?: object;
}
export declare function createDefaultTauriFsAdapter(basePath?: string, options?: TauriFsAdapterOptions): Promise<TauriFsAdapter>;
