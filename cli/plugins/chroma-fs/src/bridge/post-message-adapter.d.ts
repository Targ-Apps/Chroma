import type { TauriFsAdapter } from "../types.js";
export interface PostMessageAdapterOptions {
    targetOrigin?: string;
    timeoutMs?: number;
}
export declare function createPostMessageAdapter(options?: PostMessageAdapterOptions): TauriFsAdapter;
export declare function isInIframe(): boolean;
export declare function hasTauriRuntime(): boolean;
