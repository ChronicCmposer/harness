import { Plugin, Tool } from "@opencode/plugin/effect";
import { Effect, Schema } from "effect";
import { findRepoRoot, planBump, planReleaseBuild, planReleasePublish } from "./config.ts";
import { planCommit } from "./commit.ts";
import { commitOutcome, formatJobOutcome } from "./outcome.ts";
import type { JobResult } from "./runner.ts";
import {
  cancelJob,
  pollJob,
  startJob,
} from "./runner.ts";

function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  return String(error);
}

function attempt<A>(label: string, run: () => A) {
  return Effect.try({
    try: run,
    catch: (error) =>
      new Tool.Error({ message: `${label}: ${errorMessage(error)}` }),
  });
}

function finishGeneric(result: JobResult, title: string) {
  const outcome = formatJobOutcome(result, title);
  if (!outcome.ok) {
    return Effect.fail(
      new Tool.Error({ message: outcome.content, metadata: outcome.metadata }),
    );
  }
  return Effect.succeed({
    content: outcome.content,
    metadata: outcome.metadata,
  });
}

function finishCommit(result: JobResult) {
  const outcome = commitOutcome(result);
  if (!outcome.ok) {
    return Effect.fail(
      new Tool.Error({
        message: outcome.errorMessage,
        metadata: outcome.metadata,
      }),
    );
  }
  return Effect.succeed({
    content: outcome.content,
    metadata: outcome.metadata,
  });
}

function waitForJob(
  jobDir: string,
  context: any,
  toolName: string,
  title: string,
  finish: (result: JobResult) => Effect.Effect<any, Tool.Error>,
) {
  return Effect.gen(function* () {
    let lastProgress = 0;
    for (;;) {
      const snapshot = yield* attempt(`poll ${toolName}`, () =>
        pollJob(jobDir),
      );
      if (snapshot.done && snapshot.result) {
        return yield* finish(snapshot.result);
      }
      const now = Date.now();
      if (now - lastProgress >= 1000) {
        lastProgress = now;
        yield* context
          .progress({
            tool: toolName,
            step: snapshot.currentLabel ?? `step ${snapshot.state.currentStep + 1}`,
            elapsedMs: snapshot.elapsedMs,
          })
          .pipe(Effect.ignore);
      }
      yield* Effect.sleep(250);
    }
  });
}

const noInput = Schema.Struct({});
const commitInput = Schema.Struct({ message: Schema.String });

export default Plugin.define({
  id: "harness-release",
  effect: Effect.fn(function* (ctx) {
    const root = findRepoRoot(
      ctx.location?.directory ?? process.cwd(),
    );

    yield* ctx.tool.transform((editor) => {
      editor.add({
        name: "harness_commit",
        description:
          "Commit all working tree modifications and push the current branch to every configured git remote without force. Use this tool for committing/pushing instead of inspecting git commands. Fails on a clean tree; returns the commit hash and per-remote push results.",
        input: commitInput,
        options: { codemode: true },
        execute: Tool.durable({
          start: (input: { message: string }, context) =>
            Effect.gen(function* () {
              const plan = yield* attempt("prepare commit", () =>
                planCommit(root, input.message),
              );
              return yield* attempt("start commit", () =>
                startJob({
                  tool: "harness_commit",
                  root,
                  callId: context.id,
                  steps: plan.steps,
                }),
              );
            }),
          wait: (data: { format: number; jobDir: string }, context) =>
            waitForJob(
              data.jobDir,
              context,
              "harness_commit",
              "commit",
              finishCommit,
            ),
          cancel: (data: { format: number; jobDir: string }) =>
            attempt("cancel commit", () => cancelJob(data.jobDir)),
        }),
      });

      editor.add({
        name: "harness_bump_patch",
        description:
          "Create and push the next patch version tag (vX.Y.Z) using bazel run //:bump_version -- patch (thin wrapper around the pinned workspace-tools bump_version, supplying --branch main --message-prefix harness). Requires branch main, a clean tree, remotes synced with local HEAD, and the latest tag reachable from HEAD.",
        input: noInput,
        options: { codemode: true },
        execute: Tool.durable({
          start: (_input: Record<string, never>, context) =>
            Effect.gen(function* () {
              const steps = yield* attempt("prepare patch bump", () =>
                planBump("patch"),
              );
              return yield* attempt("start patch bump", () =>
                startJob({
                  tool: "harness_bump_patch",
                  root,
                  callId: context.id,
                  steps,
                }),
              );
            }),
          wait: (data: { format: number; jobDir: string }, context) =>
            waitForJob(
              data.jobDir,
              context,
              "harness_bump_patch",
              "patch bump",
              (result) => finishGeneric(result, "patch bump"),
            ),
          cancel: (data: { format: number; jobDir: string }) =>
            attempt("cancel patch bump", () => cancelJob(data.jobDir)),
        }),
      });

      editor.add({
        name: "harness_release_build",
        description:
          "Build the Harness OpenCode and DeepSeek release deployment archives, the libharness archive, and the libmcp and libmcp-opencode archives in the release config with bazel build --config=release --remote_download_outputs=toplevel --jobs=1, bootstrapping workspace_status when missing. Use this tool instead of searching the repository for release build commands.",
        input: noInput,
        options: { codemode: true },
        execute: Tool.durable({
          start: (_input: Record<string, never>, context) =>
            Effect.gen(function* () {
              const steps = yield* attempt("prepare release build", () =>
                planReleaseBuild(root),
              );
              return yield* attempt("start release build", () =>
                startJob({
                  tool: "harness_release_build",
                  root,
                  callId: context.id,
                  steps,
                }),
              );
            }),
          wait: (data: { format: number; jobDir: string }, context) =>
            waitForJob(
              data.jobDir,
              context,
              "harness_release_build",
              "release build",
              (result) => finishGeneric(result, "release build"),
            ),
          cancel: (data: { format: number; jobDir: string }) =>
            attempt("cancel release build", () => cancelJob(data.jobDir)),
        }),
      });

      editor.add({
        name: "harness_release_publish",
        description:
          "Build both Harness release deployment archives plus the libharness, libmcp, and libmcp-opencode archives first, then run bazel run --config=release --jobs=1 //:publish. This is the complete release build and publish operation; use this tool instead of searching the repository for publish commands.",
        input: noInput,
        options: { codemode: true },
        execute: Tool.durable({
          start: (_input: Record<string, never>, context) =>
            Effect.gen(function* () {
              const steps = yield* attempt("prepare release publish", () =>
                planReleasePublish(root),
              );
              return yield* attempt("start release publish", () =>
                startJob({
                  tool: "harness_release_publish",
                  root,
                  callId: context.id,
                  steps,
                }),
              );
            }),
          wait: (data: { format: number; jobDir: string }, context) =>
            waitForJob(
              data.jobDir,
              context,
              "harness_release_publish",
              "release publish",
              (result) => finishGeneric(result, "release publish"),
            ),
          cancel: (data: { format: number; jobDir: string }) =>
            attempt("cancel release publish", () => cancelJob(data.jobDir)),
        }),
      });
    });
  }),
});
