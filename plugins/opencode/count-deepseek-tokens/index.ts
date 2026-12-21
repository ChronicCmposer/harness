import { open } from "node:fs/promises"
import path from "node:path"

const DEFAULT_PYTHON = "/usr/bin/python3.15"
const DEFAULT_SCRIPT = "/config/opencode/plugins/count-deepseek-tokens/count_tokens.py"
const TIMEOUT_MS = 300_000
const STDERR_METADATA_LIMIT = 4_000

function resolveRuntime(): { python: string; script: string } {
  const python = process.env.COUNT_DEEPSEEK_TOKENS_PYTHON || DEFAULT_PYTHON
  const script = process.env.COUNT_DEEPSEEK_TOKENS_SCRIPT || DEFAULT_SCRIPT
  if (!path.isAbsolute(python)) {
    throw new Error(`COUNT_DEEPSEEK_TOKENS_PYTHON must be an absolute path: ${python}`)
  }
  if (!path.isAbsolute(script)) {
    throw new Error(`COUNT_DEEPSEEK_TOKENS_SCRIPT must be an absolute path: ${script}`)
  }
  return { python, script }
}

// Open once so the same descriptor that is checked is the one handed to the
// Python child; this avoids a stat-then-open race and proves the file is
// actually readable.
async function openRegularFile(candidate: string) {
  if (!path.isAbsolute(candidate)) {
    throw new Error(`path must be absolute: ${candidate}`)
  }

  const handle = await open(candidate, "r").catch((error: unknown) => {
    const reason = error instanceof Error ? error.message : String(error)
    throw new Error(`path is not a readable file: ${candidate} (${reason})`)
  })

  const info = await handle.stat().catch(async (error: unknown) => {
    await handle.close()
    throw error
  })
  if (!info.isFile()) {
    await handle.close()
    throw new Error(`path is not a regular file: ${candidate}`)
  }

  return handle
}

function summarizeStderr(stderr: string): string | undefined {
  const text = stderr.trim()
  if (!text) return undefined
  if (text.length <= STDERR_METADATA_LIMIT) return text
  return `${text.slice(0, STDERR_METADATA_LIMIT)}\n…(${text.length - STDERR_METADATA_LIMIT} more characters)`
}

async function countTokens(filePath: string, abort: AbortSignal) {
  if (abort.aborted) throw new Error("count_deepseek_tokens cancelled")

  const { python, script } = resolveRuntime()
  const handle = await openRegularFile(filePath)
  try {
    // Detach so the child leads its own process group. Aborting or timing out
    // can then signal the whole subtree; killing only the launcher would leave
    // pipe-holding grandchildren behind and block until they exit.
    const child = Bun.spawn({
      cmd: [python, script],
      cwd: path.dirname(script),
      stdin: handle.fd,
      stdout: "pipe",
      stderr: "pipe",
      env: { ...process.env, PYTHONDONTWRITEBYTECODE: "1" },
      detached: true,
    })

    const killGroup = () => {
      try {
        process.kill(-child.pid, "SIGKILL")
      } catch {
        // The process group already exited.
      }
    }
    let timedOut = false
    const onAbort = () => killGroup()
    abort.addEventListener("abort", onAbort, { once: true })
    if (abort.aborted) killGroup()
    const timer = setTimeout(() => {
      timedOut = true
      killGroup()
    }, TIMEOUT_MS)

    try {
      const [stdout, stderr, exitCode] = await Promise.all([
        new Response(child.stdout).text(),
        new Response(child.stderr).text(),
        child.exited,
      ])

      if (abort.aborted) throw new Error("count_deepseek_tokens cancelled")
      if (timedOut) throw new Error(`count_tokens.py timed out after ${TIMEOUT_MS} ms`)
      if (exitCode !== 0) {
        const detail = summarizeStderr(stderr)
        const status = exitCode === null ? "signal" : `exit ${exitCode}`
        throw new Error(`count_tokens.py failed (${status})${detail ? `: ${detail}` : ""}`)
      }

      const output = stdout.trim()
      try {
        JSON.parse(output)
      } catch {
        throw new Error(`count_tokens.py returned non-JSON stdout: ${output.slice(0, 500)}`)
      }

      return { output, exitCode, stderr: summarizeStderr(stderr) }
    } finally {
      clearTimeout(timer)
      abort.removeEventListener("abort", onAbort)
      if (child.exitCode === null) killGroup()
    }
  } finally {
    await handle.close()
  }
}

export default {
  id: "count-deepseek-tokens",
  async setup(ctx) {
    await ctx.tool.transform((editor) =>
      editor.add({
        name: "count_deepseek_tokens",
        description:
          "Count DeepSeek tokens in a text file using the packaged Python tokenizer. Requires an absolute path to a UTF-8 text file and returns the tool's JSON report.",
        input: {
          type: "object",
          properties: {
            path: {
              type: "string",
              description: "Absolute path to a UTF-8 text file anywhere on the system",
            },
          },
          required: ["path"],
          additionalProperties: false,
        },
        async execute(
          args: { path: string },
          context?: { signal?: AbortSignal },
        ) {
          const signal = context?.signal ?? new AbortController().signal
          if (signal.aborted) throw new Error("count_deepseek_tokens cancelled")
          const { output, exitCode, stderr } = await countTokens(args.path, signal)
          return {
            content: output,
            metadata: { exitCode, ...(stderr === undefined ? {} : { stderr }) },
          }
        },
      }),
    )
  },
}
