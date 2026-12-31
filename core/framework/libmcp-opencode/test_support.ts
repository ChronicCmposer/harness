export async function flushAsync(rounds = 50): Promise<void> {
  for (let index = 0; index < rounds; index += 1) {
    await Promise.resolve();
  }
}

export interface ScheduledTask {
  id: number;
  delayMs: number;
  callback: () => void;
}

export class FakeScheduler {
  tasks: ScheduledTask[] = [];
  private nextId = 1;

  setTimeout = (callback: () => void, delayMs: number): unknown => {
    const id = this.nextId;
    this.nextId += 1;
    this.tasks.push({ id, delayMs, callback });
    return id;
  };

  clearTimeout = (handle: unknown): void => {
    const id = handle as number;
    this.tasks = this.tasks.filter((task) => task.id !== id);
  };

  takeNext(): ScheduledTask {
    const task = this.tasks.shift();
    if (!task) throw new Error("no scheduled task");
    return task;
  }

  async runNext(): Promise<ScheduledTask> {
    const task = this.takeNext();
    task.callback();
    await flushAsync();
    return task;
  }
}

export class FakeMcpEditor {
  servers = new Map<string, Record<string, unknown>>();

  set(name: string, config: Record<string, unknown>): void {
    this.servers.set(name, config);
  }

  remove(name: string): void {
    this.servers.delete(name);
  }

  get(name: string): Record<string, unknown> | undefined {
    return this.servers.get(name);
  }
}

export class FakeMcp {
  editor = new FakeMcpEditor();
  transformCalls = 0;
  reloadCalls = 0;
  disposeCalls = 0;
  reloadError: unknown;
  callback: ((editor: FakeMcpEditor) => void) | undefined;

  async transform(
    callback: (editor: FakeMcpEditor) => void,
  ): Promise<{ dispose: () => Promise<void> }> {
    this.transformCalls += 1;
    this.callback = callback;
    callback(this.editor);
    return {
      dispose: async () => {
        this.disposeCalls += 1;
      },
    };
  }

  async reload(): Promise<void> {
    this.reloadCalls += 1;
    if (this.reloadError !== undefined) throw this.reloadError;
    this.callback?.(this.editor);
  }
}

export class FakeMcpContext {
  mcp = new FakeMcp();
  location = { directory: "/workspace" };
  experimental = {
    automation: {
      list: async () => {
        throw new Error("automation must not be used by the generic factory");
      },
      delete: async () => {
        throw new Error("automation must not be used by the generic factory");
      },
    },
  };
}
