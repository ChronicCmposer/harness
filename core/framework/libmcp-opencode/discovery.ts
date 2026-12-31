import { defaultTimerScheduler, type TimerScheduler } from "./scheduler.ts";

export const DEFAULT_RETRY_INTERVAL_MS = 2_000;
export const DEFAULT_REFRESH_INTERVAL_MS = 30_000;

export interface ServiceDiscoveryOptions {
  resolve: (signal: AbortSignal) => Promise<string | null>;
  onChange: (url: string | null) => void | Promise<void>;
  retryIntervalMs?: number;
  refreshIntervalMs?: number;
  scheduler?: TimerScheduler;
}

function requireIntervalMs(
  value: number | undefined,
  fallback: number,
  label: string,
): number {
  if (value === undefined) return fallback;
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    Math.floor(value) !== value ||
    value <= 0 ||
    value > 2_147_483_647
  ) {
    throw new Error(`invalid ${label}`);
  }
  return value;
}

export class ServiceDiscovery {
  private readonly resolveUrl: (
    signal: AbortSignal,
  ) => Promise<string | null>;
  private readonly onChange: (url: string | null) => void | Promise<void>;
  private readonly retryIntervalMs: number;
  private readonly refreshIntervalMs: number;
  private readonly scheduler: TimerScheduler;
  private currentUrl: string | null = null;
  private timer: unknown;
  private controller: AbortController | undefined;
  private stopped = true;
  private generation = 0;

  constructor(options: ServiceDiscoveryOptions) {
    if (typeof options.resolve !== "function") {
      throw new Error("invalid resolve callback");
    }
    if (typeof options.onChange !== "function") {
      throw new Error("invalid onChange callback");
    }
    this.resolveUrl = options.resolve;
    this.onChange = options.onChange;
    this.retryIntervalMs = requireIntervalMs(
      options.retryIntervalMs,
      DEFAULT_RETRY_INTERVAL_MS,
      "retryIntervalMs",
    );
    this.refreshIntervalMs = requireIntervalMs(
      options.refreshIntervalMs,
      DEFAULT_REFRESH_INTERVAL_MS,
      "refreshIntervalMs",
    );
    this.scheduler = options.scheduler ?? defaultTimerScheduler;
  }

  get url(): string | null {
    return this.currentUrl;
  }

  start(): void {
    if (!this.stopped) return;
    this.stopped = false;
    void this.run();
  }

  stop(): void {
    this.stopped = true;
    this.generation += 1;
    if (this.timer !== undefined) {
      this.scheduler.clearTimeout(this.timer);
      this.timer = undefined;
    }
    this.controller?.abort();
    this.controller = undefined;
  }

  private schedule(delayMs: number): void {
    if (this.stopped) return;
    const generation = this.generation;
    this.timer = this.scheduler.setTimeout(() => {
      this.timer = undefined;
      if (this.stopped || generation !== this.generation) return;
      void this.run();
    }, delayMs);
  }

  private async run(): Promise<void> {
    if (this.stopped) return;
    const generation = this.generation;
    const controller = new AbortController();
    this.controller = controller;
    let nextUrl: string | null = null;
    try {
      nextUrl = (await this.resolveUrl(controller.signal)) ?? null;
    } catch {
      nextUrl = null;
    }
    if (this.controller === controller) this.controller = undefined;
    if (this.stopped || generation !== this.generation) return;
    if (nextUrl !== this.currentUrl) {
      try {
        await this.onChange(nextUrl);
      } catch {
        if (this.stopped || generation !== this.generation) return;
        this.schedule(this.retryIntervalMs);
        return;
      }
      if (this.stopped || generation !== this.generation) return;
      this.currentUrl = nextUrl;
    }
    this.schedule(
      this.currentUrl === null
        ? this.retryIntervalMs
        : this.refreshIntervalMs,
    );
  }
}
