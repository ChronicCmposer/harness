import {
  DEFAULT_LOOKUP_TIMEOUT_MS,
  resolveMdnsService,
  type MdnsService,
  type ResolveMdnsServiceOptions,
} from "./resolver.ts";
import {
  DEFAULT_REFRESH_INTERVAL_MS,
  DEFAULT_RETRY_INTERVAL_MS,
  ServiceDiscovery,
} from "./discovery.ts";
import type { TimerScheduler } from "./scheduler.ts";

export const MCP_PROTOCOL = "2026-07-28";

const MAX_INTERVAL_MS = 2_147_483_647;
const MAX_LOOKUP_TIMEOUT_MS = 60_000;
const MAX_TXT_ENTRY_BYTES = 255;

export interface McpEditor {
  set(name: string, config: Record<string, unknown>): void;
  remove(name: string): void;
}

export interface McpRegistration {
  dispose?: () => Promise<void> | void;
}

export interface McpBridge {
  transform(
    callback: (editor: McpEditor) => void,
  ): Promise<McpRegistration | void>;
  reload(): Promise<void> | void;
}

export interface McpDiscoveryContext {
  mcp: McpBridge;
}

export interface McpDiscoveryPlugin {
  id: string;
  setup(ctx: McpDiscoveryContext): Promise<() => Promise<void>>;
}

export type ResolveMcpService = (
  options: ResolveMdnsServiceOptions,
) => Promise<MdnsService | null>;

export interface McpDiscoveryPluginOptions {
  serverName: string;
  serviceType: string;
  instanceName: string;
  buildUrl: (service: MdnsService) => string;
  expectedTxt?: Record<string, string>;
  lookupTimeoutMs?: number;
  retryIntervalMs?: number;
  refreshIntervalMs?: number;
  scheduler?: TimerScheduler;
  resolveService?: ResolveMcpService;
}

interface ResolvedPluginOptions {
  serverName: string;
  serviceType: string;
  instanceName: string;
  buildUrl: (service: MdnsService) => string;
  expectedTxt: Record<string, string>;
  lookupTimeoutMs: number;
  retryIntervalMs: number;
  refreshIntervalMs: number;
  scheduler: TimerScheduler | undefined;
  resolveService: ResolveMcpService;
}

function requireText(value: unknown, label: string): string {
  if (typeof value !== "string" || value.length === 0) {
    throw new Error(`invalid ${label}`);
  }
  return value;
}

function requireInteger(
  value: unknown,
  fallback: number,
  minimum: number,
  maximum: number,
  label: string,
): number {
  if (value === undefined) return fallback;
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    Math.floor(value) !== value ||
    value < minimum ||
    value > maximum
  ) {
    throw new Error(`invalid ${label}`);
  }
  return value;
}

function validateTxtText(value: string): void {
  for (let index = 0; index < value.length; index += 1) {
    const code = value.charCodeAt(index);
    if (code < 0x20 || code > 0x7e) throw new Error("invalid expectedTxt");
  }
}

function parseExpectedTxt(value: unknown): Record<string, string> {
  if (value === undefined) return {};
  if (
    typeof value !== "object" ||
    value === null ||
    Array.isArray(value)
  ) {
    throw new Error("invalid expectedTxt");
  }
  const entries: Array<[string, string]> = [];
  for (const [key, entry] of Object.entries(value)) {
    if (key.length === 0 || key.includes("=")) {
      throw new Error("invalid expectedTxt");
    }
    if (typeof entry !== "string") throw new Error("invalid expectedTxt");
    validateTxtText(key);
    validateTxtText(entry);
    if (key.length + entry.length + 1 > MAX_TXT_ENTRY_BYTES) {
      throw new Error("invalid expectedTxt");
    }
    entries.push([key, entry]);
  }
  return Object.fromEntries(entries);
}

function parseScheduler(value: unknown): TimerScheduler | undefined {
  if (value === undefined) return undefined;
  if (
    typeof value !== "object" ||
    value === null ||
    typeof (value as TimerScheduler).setTimeout !== "function" ||
    typeof (value as TimerScheduler).clearTimeout !== "function"
  ) {
    throw new Error("invalid scheduler");
  }
  return value as TimerScheduler;
}

function parsePluginOptions(options: unknown): ResolvedPluginOptions {
  if (typeof options !== "object" || options === null) {
    throw new Error("invalid plugin options");
  }
  const value = options as Record<string, unknown>;
  const buildUrl = value.buildUrl;
  if (typeof buildUrl !== "function") {
    throw new Error("invalid buildUrl");
  }
  const resolveService =
    value.resolveService === undefined
      ? resolveMdnsService
      : value.resolveService;
  if (typeof resolveService !== "function") {
    throw new Error("invalid resolveService");
  }
  const scheduler = parseScheduler(value.scheduler);
  return {
    serverName: requireText(value.serverName, "serverName"),
    serviceType: requireText(value.serviceType, "serviceType"),
    instanceName: requireText(value.instanceName, "instanceName"),
    buildUrl: buildUrl as (service: MdnsService) => string,
    expectedTxt: parseExpectedTxt(value.expectedTxt),
    lookupTimeoutMs: requireInteger(
      value.lookupTimeoutMs,
      DEFAULT_LOOKUP_TIMEOUT_MS,
      1,
      MAX_LOOKUP_TIMEOUT_MS,
      "lookupTimeoutMs",
    ),
    retryIntervalMs: requireInteger(
      value.retryIntervalMs,
      DEFAULT_RETRY_INTERVAL_MS,
      1,
      MAX_INTERVAL_MS,
      "retryIntervalMs",
    ),
    refreshIntervalMs: requireInteger(
      value.refreshIntervalMs,
      DEFAULT_REFRESH_INTERVAL_MS,
      1,
      MAX_INTERVAL_MS,
      "refreshIntervalMs",
    ),
    scheduler,
    resolveService: resolveService as ResolveMcpService,
  };
}

function requireContext(ctx: unknown): McpDiscoveryContext {
  if (typeof ctx !== "object" || ctx === null) {
    throw new Error("invalid plugin context");
  }
  const mcp = (ctx as { mcp?: unknown }).mcp;
  if (typeof mcp !== "object" || mcp === null) {
    throw new Error("invalid plugin context");
  }
  if (typeof (mcp as McpBridge).transform !== "function") {
    throw new Error("invalid plugin context");
  }
  if (typeof (mcp as McpBridge).reload !== "function") {
    throw new Error("invalid plugin context");
  }
  return ctx as McpDiscoveryContext;
}

export function createMcpDiscoveryPlugin(
  options: McpDiscoveryPluginOptions,
): McpDiscoveryPlugin {
  const config = parsePluginOptions(options);
  return {
    id: config.serverName,
    async setup(rawContext: McpDiscoveryContext): Promise<() => Promise<void>> {
      const ctx = requireContext(rawContext);
      let disposed = false;
      let currentUrl: string | null = null;
      let registration: McpRegistration | void;
      const discovery = new ServiceDiscovery({
        resolve: async (signal) => {
          const resolveOptions: ResolveMdnsServiceOptions = {
            serviceType: config.serviceType,
            instanceName: config.instanceName,
            expectedTxt: { ...config.expectedTxt },
            timeoutMs: config.lookupTimeoutMs,
            signal,
          };
          if (config.scheduler !== undefined) {
            resolveOptions.scheduler = config.scheduler;
          }
          const service = await config.resolveService(resolveOptions);
          if (service === null) return null;
          const url = config.buildUrl(service);
          if (typeof url !== "string" || url.length === 0) {
            throw new Error("invalid MCP server URL");
          }
          return url;
        },
        onChange: async (url) => {
          if (disposed) return;
          const previousUrl = currentUrl;
          currentUrl = url;
          try {
            await ctx.mcp.reload();
          } catch (error) {
            if (!disposed) currentUrl = previousUrl;
            throw error;
          }
          if (disposed) currentUrl = null;
        },
        retryIntervalMs: config.retryIntervalMs,
        refreshIntervalMs: config.refreshIntervalMs,
        scheduler: config.scheduler,
      });
      try {
        registration = await ctx.mcp.transform((editor) => {
          if (disposed) return;
          if (currentUrl === null) {
            editor.remove(config.serverName);
            return;
          }
          editor.set(config.serverName, {
            type: "remote",
            url: currentUrl,
            protocol: MCP_PROTOCOL,
          });
        });
        discovery.start();
      } catch (error) {
        discovery.stop();
        await disposeRegistration(registration);
        throw error;
      }
      return async () => {
        if (disposed) return;
        disposed = true;
        discovery.stop();
        currentUrl = null;
        const current = registration;
        registration = undefined;
        await disposeRegistration(current);
      };
    },
  };
}

async function disposeRegistration(
  registration: McpRegistration | void,
): Promise<void> {
  if (
    registration &&
    typeof registration === "object" &&
    typeof registration.dispose === "function"
  ) {
    await registration.dispose();
  }
}
