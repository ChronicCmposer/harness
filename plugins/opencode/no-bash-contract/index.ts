// Strip the verbose behavior contract that opencode renders for the effective
// shell tool before it reaches the model. Tool transforms update only the
// effective shell tool's description (`shell`, falling back to `bash` when
// that is the shell tool exposed), leaving all other tools unchanged.
//
// An empty string fully eliminates the contract. Set a terse line instead if
// the model has trouble selecting the tool or using `workdir`:
//   const BASH_DESCRIPTION = "Executes a shell command."
const BASH_DESCRIPTION = ""

export default {
  id: "no-bash-contract",
  async setup(ctx) {
    await ctx.tool.transform((editor) => {
      const tools = editor.list()
      const shellTool =
        tools.find((tool) => tool.id === "shell") ??
        tools.find((tool) => tool.id === "bash")
      if (!shellTool) return
      editor.update(shellTool.id, (tool) => {
        tool.description = BASH_DESCRIPTION
      })
    })
  },
}
