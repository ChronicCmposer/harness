const TOOL_DESCRIPTIONS: Record<string, { description: string; properties?: Record<string, string> }> = {
  shell: { description: "" },
  bash: { description: "" },
  subagent: {
    description: "Spawn a background agent in a child session. Returns immediately with a sessionID; results arrive when idle. Continue by passing sessionID. Do not poll.",
    properties: {
      agent: "Subagent type.",
      description: "Short task label.",
      prompt: "Task for the subagent.",
      model: "Omit unless explicitly requested; providerID/modelID, optionally #variant.",
      sessionID: "Existing subagent session to follow up.",
    },
  },
  execute: {
    description: "Run plain JavaScript in a confined runtime; each call is fresh. Use fetch for HTTP; no imports, filesystem, or timers. Call catalog/search tools via tools with exact names and await what matters.",
  },
}

export default {
  id: "no-bash-contract",
  async setup(ctx) {
    await ctx.tool.transform((editor) => {
      for (const tool of editor.list()) {
        const replacement = TOOL_DESCRIPTIONS[tool.id]
        if (!replacement) continue
        editor.update(tool.id, (current) => {
          current.description = replacement.description
          const properties = current.input?.properties
          if (!properties || !replacement.properties) return
          for (const [name, description] of Object.entries(replacement.properties)) {
            const property = properties[name]
            if (property) property.description = description
          }
        })
      }
    })
  },
}
