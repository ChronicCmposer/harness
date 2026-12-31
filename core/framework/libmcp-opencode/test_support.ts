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
