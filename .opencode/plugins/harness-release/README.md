# harness-release OpenCode plugin

Project-local OpenCode plugin (Effect API, durable tools) for the routine
Harness release operations:

- `harness_commit` — commit all working-tree modifications and push the
  current branch to every configured remote without force.
- `harness_bump_patch` — create and push the next annotated patch tag via
  `bazel run //:bump_version -- patch`; the thin wrapper resolves the pinned
  workspace-tools binary and supplies `--branch main --message-prefix harness`.
- `harness_release_build` — bootstrap `workspace_status` when missing, then
  build both release deployment archives with
  `bazel build --config=release --jobs=1 //:harness_opencode_arm64_deployment //:harness_deepseek_arm64_deployment`.
- `harness_release_publish` — run the release build first, then
  `bazel run --config=release --jobs=1 //:publish`.

This plugin is project-local only. It is not part of the OpenCode image plugin
archives, deployment plugin index, or `/config/opencode/plugins`.

The plugin modules stay free of host imports except `index.ts`. Durable call
state and full logs live under
`$XDG_STATE_HOME/opencode/harness-release/<project-hash>/<call-key>/`
(falling back to `$HOME/.local/state`), with 7-day opportunistic pruning.

Verification tooling lives in this directory as well:

```sh
bazel test //.opencode/plugins/harness-release:plugin_test
```

`plugin_test` runs the TypeScript tests under the pinned Bun runtime and checks
the bundle graph with OpenCode host packages kept external. Test files are not
loaded as plugins: OpenCode discovers the directory as one plugin whose entry is
`index.ts`.
