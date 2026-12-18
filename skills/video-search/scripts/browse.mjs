// Agent-driven Playwright step runner (design §5.5).
// bun scripts/browse.mjs --steps '<JSON array>' | --steps @steps.json [--state state.json] [--timeout 60]
import { chmodSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const PLAYWRIGHT_WS_ENDPOINT = process.env.PLAYWRIGHT_WS_ENDPOINT?.trim() || null;
const STEP_NAMES = new Set(["goto", "click", "wait", "scroll", "eval", "dump"]);
const COMPANIONS = { eval: new Set(["inject"]), click: new Set(["optional"]) };
const MISSING_PLAYWRIGHT = "playwright not installed: shared skills/node_modules is missing";
class TimeoutError extends Error {}
function errorText(error) {
  return String(error?.message ?? error);
}
function isTimeout(error) {
  if (error instanceof TimeoutError) return true;
  if (error?.name === "TimeoutError") return true;
  return /timeout \d+ms exceeded/i.test(errorText(error));
}
function emit(result, exitCode) {
  process.stdout.write(JSON.stringify(result) + "\n");
  process.exitCode = exitCode;
}
function failFast(reason) {
  emit({ ok: false, steps: [], error: reason }, 2);
}
function parseArgsOrNull() {
  try {
    const { values } = parseArgs({
      options: {
        steps: { type: "string" },
        state: { type: "string" },
        timeout: { type: "string" },
      },
      strict: true,
    });
    return values;
  } catch (error) {
    failFast(`invalid arguments: ${error.message}`);
    return null;
  }
}
function readSteps(raw) {
  const text = raw.startsWith("@") ? readFileSync(raw.slice(1), "utf8") : raw;
  const parsed = JSON.parse(text);
  if (!Array.isArray(parsed)) throw new Error("--steps must be a JSON array");
  return parsed;
}
function stepName(step) {
  if (!step || typeof step !== "object" || Array.isArray(step)) return null;
  const names = Object.keys(step).filter((key) => key !== "optional" && key !== "inject");
  if (names.length !== 1 || !STEP_NAMES.has(names[0])) return null;
  return names[0];
}
function validateSteps(steps) {
  for (const step of steps) {
    const name = stepName(step);
    if (name === null) throw new Error(`unknown step: ${JSON.stringify(step)}`);
    const allowed = COMPANIONS[name] ?? new Set();
    const extra = Object.keys(step).filter((key) => key !== name && !allowed.has(key));
    if (extra.length > 0) throw new Error(`unknown step: ${JSON.stringify(step)}`);
  }
}
function loadCookies(statePath) {
  if (!statePath || !existsSync(statePath)) return [];
  const state = JSON.parse(readFileSync(statePath, "utf8"));
  return Array.isArray(state) ? state : state.cookies ?? [];
}
function saveCookies(statePath, cookies) {
  if (!statePath) return;
  writeFileSync(statePath, JSON.stringify({ cookies }, null, 2) + "\n", { mode: 0o600 });
  chmodSync(statePath, 0o600);
}
function withDeadline(promise, ms) {
  let timer;
  const expiry = new Promise((_, reject) => { timer = setTimeout(() => reject(new TimeoutError("timeout")), ms); });
  return Promise.race([promise, expiry]).finally(() => clearTimeout(timer));
}
function requireSerializable(value) {
  if (JSON.stringify(value) === undefined) throw new Error("eval result is not JSON-serializable");
  return value;
}
function locatorFor(page, click) {
  if (click.selector) return page.locator(click.selector);
  if (typeof click.text === "string") return page.getByText(click.text);
  throw new Error("click requires text or selector");
}
async function runClick(page, step, remaining) {
  const click = step.click && typeof step.click === "object" ? step.click : {};
  const locator = locatorFor(page, click);
  if ((await locator.count()) === 0) {
    if (step.optional !== true) throw new Error("click: no matching element");
    return false;
  }
  await locator.first().click({ timeout: remaining });
  return true;
}
async function runWait(page, step, remaining) {
  const wait = step.wait && typeof step.wait === "object" ? step.wait : {};
  if (typeof wait.selector === "string") { await page.waitForSelector(wait.selector, { timeout: remaining }); return true; }
  const ms = Number.isFinite(wait.ms) ? Math.max(0, wait.ms) : 0;
  await page.waitForTimeout(Math.min(ms, remaining));
  return true;
}
async function runScroll(page, step, remaining) {
  const scroll = step.scroll && typeof step.scroll === "object" ? step.scroll : {};
  const times = Number.isFinite(scroll.times) ? Math.max(0, scroll.times) : 0;
  const pauseMs = Number.isFinite(scroll.pause_ms) ? Math.max(0, scroll.pause_ms) : 0;
  for (let i = 0; i < times; i += 1) {
    await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
    await page.waitForTimeout(Math.min(pauseMs, Math.max(0, remaining)));
  }
  const height = () => Math.max(document.body.scrollHeight, document.documentElement.scrollHeight);
  return page.evaluate(height);
}
async function runEval(page, step, remaining) {
  // Inject snippets with page.evaluate (CDP), not addScriptTag: live YouTube's
  // Trusted Types CSP rejects DOM script injection (D25).
  for (const relativePath of Array.isArray(step.inject) ? step.inject : []) {
    await page.evaluate(readFileSync(resolve(SCRIPT_DIR, relativePath), "utf8"));
  }
  page.setDefaultTimeout(remaining);
  return requireSerializable(await page.evaluate(step.eval));
}
async function runDump(page, step) {
  const dump = step.dump && typeof step.dump === "object" ? step.dump : {};
  const maxChars = Number.isFinite(dump.max_chars) ? dump.max_chars : 20000;
  const readers = {
    html: () => page.content(),
    text: () => page.evaluate(() => document.body?.innerText ?? ""),
    initial_data: () => page.evaluate(() => JSON.stringify(window.ytInitialData) ?? ""),
  };
  const read = readers[dump.what];
  if (!read) throw new Error(`dump: unknown what ${JSON.stringify(dump.what)}`);
  return String((await read()) ?? "").slice(0, maxChars);
}
async function executeStep(page, step, name, remaining) {
  switch (name) {
    case "goto": await page.goto(step.goto, { waitUntil: "domcontentloaded", timeout: remaining }); return page.url();
    case "click": return runClick(page, step, remaining);
    case "wait": return runWait(page, step, remaining);
    case "scroll": return runScroll(page, step, remaining);
    case "eval": return runEval(page, step, remaining);
    case "dump": return runDump(page, step);
    default: throw new Error(`unknown step: ${name}`);
  }
}
async function runSteps(page, steps, deadline) {
  const results = [];
  let expired = false;
  for (const step of steps) {
    const name = stepName(step);
    const remaining = deadline - Date.now();
    if (expired || remaining <= 0) {
      expired = true;
      results.push({ step: name, ok: false, error: "timeout" });
      continue;
    }
    try {
      const value = await withDeadline(executeStep(page, step, name, remaining), remaining);
      results.push({ step: name, ok: true, value });
    } catch (error) {
      const timedOut = isTimeout(error);
      if (timedOut) expired = true;
      results.push({ step: name, ok: false, error: timedOut ? "timeout" : errorText(error) });
    }
  }
  return results;
}
async function closeBrowser(browser) {
  if (!browser) return null;
  try {
    await browser.close();
    return null;
  } catch (error) {
    return `close failed: ${errorText(error)}`;
  }
}
async function main() {
  const args = parseArgsOrNull();
  if (!args) return;
  if (!args.steps) return failFast("missing --steps");
  const timeoutSeconds = args.timeout === undefined ? 60 : Number(args.timeout);
  if (!Number.isFinite(timeoutSeconds) || timeoutSeconds <= 0) return failFast(`invalid --timeout: ${args.timeout}`);
  const deadline = Date.now() + timeoutSeconds * 1000;

  let steps;
  try {
    steps = readSteps(args.steps);
    validateSteps(steps);
  } catch (error) {
    return failFast(`invalid --steps: ${error.message}`);
  }

  let playwright;
  try {
    playwright = await import("playwright");
  } catch {
    return emit({ ok: false, steps: [], error: MISSING_PLAYWRIGHT }, 3);
  }

  let browser;
  let results = [];
  let error = null;
  try {
    const browserOptions = { timeout: Math.max(1, deadline - Date.now()) };
    browser = PLAYWRIGHT_WS_ENDPOINT
      ? await playwright.chromium.connect(PLAYWRIGHT_WS_ENDPOINT, browserOptions)
      : await playwright.chromium.launch({ headless: true, ...browserOptions });
    const context = await browser.newContext({ bypassCSP: true });
    const cookies = loadCookies(args.state);
    if (cookies.length > 0) await context.addCookies(cookies);
    const page = await context.newPage();
    results = await runSteps(page, steps, deadline);
    try {
      saveCookies(args.state, await context.cookies());
    } catch (saveError) {
      error = `save state failed: ${errorText(saveError)}`;
    }
  } catch (thrown) {
    error = errorText(thrown);
  }

  const closeError = await closeBrowser(browser);
  if (closeError) error = error === null ? closeError : `${error}; ${closeError}`;
  const ok = error === null && results.every((result) => result.ok);
  emit(error === null ? { ok, steps: results } : { ok, steps: results, error }, 0);
}

await main();
