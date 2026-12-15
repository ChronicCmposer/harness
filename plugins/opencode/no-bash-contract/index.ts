import { type Plugin } from "@opencode-ai/plugin"

// Strip the verbose behavior contract that opencode renders for the `bash`
// tool before it reaches the model. The registry calls the `tool.definition`
// hook after building a tool's description and reads `output.description` back
// afterwards, so mutating it here is the supported way to drop the prose
// without patching core.
//
// An empty string fully eliminates the contract. Set a terse line instead if
// the model has trouble selecting the tool or using `workdir`:
//   const BASH_DESCRIPTION = "Executes a shell command."
const BASH_DESCRIPTION = ""

export const noBashContract: Plugin = async () => ({
  "tool.definition": async (input, output) => {
    if (input.toolID !== "bash") return
    output.description = BASH_DESCRIPTION
  },
})
