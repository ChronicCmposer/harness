import { execFile } from "node:child_process"
import { promisify } from "node:util"

const execFileAsync = promisify(execFile)

// Load the project's own environment via direnv.
// direnv walks up from event.cwd to find the nearest .env/.envrc (with
// load_dotenv=true in direnv.toml). `direnv export json` returns exactly the
// variables it would change, so a single call yields both keys and values
// without shell-quoting. DIRENV_* keys are internal bookkeeping (DIRENV_DIFF
// can embed the previous environment) and are never propagated.
export default {
  id: "direnv",
  async setup(ctx) {
    await ctx.shell.hook("create.before", async (event) => {
      try {
        const { stdout } = await execFileAsync("direnv", ["export", "json"], {
          cwd: event.cwd,
          maxBuffer: 1024 * 1024,
        })
        const payload = stdout.trim()
        if (payload === "") return // no .env/.envrc here; fail open silently
        const exported = JSON.parse(payload) as unknown
        if (exported === null || typeof exported !== "object" || Array.isArray(exported)) return
        for (const [key, value] of Object.entries(exported as Record<string, unknown>)) {
          if (key.startsWith("DIRENV_")) continue
          if (typeof value !== "string") continue
          event.env[key] = value
        }
      } catch (err) {
        // Fail open: no direnv, blocked .envrc, or error — never break the tool.
        console.error(`[direnv-plugin] ${event.cwd}: ${(err as Error).message}`)
      }
    })
  },
}
