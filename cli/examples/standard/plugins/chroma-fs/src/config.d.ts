import type { ChromaFsConfig, PlatformKind, StorageBackendType } from "./types.js";
export declare function mergeConfig(partial?: Partial<ChromaFsConfig>): ChromaFsConfig;
export declare function parseConfig(raw: unknown): ChromaFsConfig;
export declare function loadConfig(configPath?: string): Promise<ChromaFsConfig>;
export declare function detectPlatform(): PlatformKind;
export declare function resolveBackend(config: ChromaFsConfig, platform: PlatformKind): StorageBackendType;
export declare function defaultConfig(): ChromaFsConfig;
