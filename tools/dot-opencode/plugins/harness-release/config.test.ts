import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "bun:test";

import {
  RELEASE_TARGETS,
  findRepoRoot,
  needsWorkspaceStatusBootstrap,
  planBump,
  planReleaseBuild,
  planReleasePublish,
  workspaceStatusBinary,
} from "./config.ts";

function fixtureRoot(): string {
  return mkdtempSync(path.join(tmpdir(), "harness-config-"));
}

function addWorkspaceStatus(root: string): void {
  mkdirSync(path.join(root, "bazel-bin", "third_party", "workspace-tools"), {
    recursive: true,
  });
  writeFileSync(workspaceStatusBinary(root), "");
}

test("planBump invokes the bump_version wrapper with the requested level", () => {
  assert.deepEqual(planBump("patch"), [
    {
      key: "bump",
      label: "bump version (patch)",
      command: "bazel",
      args: ["run", "//:bump_version", "--", "patch"],
    },
  ]);
  assert.deepEqual(planBump("minor")[0].args, [
    "run",
    "//:bump_version",
    "--",
    "minor",
  ]);
  assert.deepEqual(planBump()[0].args, ["run", "//:bump_version", "--", "patch"]);
});

test("RELEASE_TARGETS includes the deployment, libharness, and libmcp archives", () => {
  assert.deepEqual(RELEASE_TARGETS, [
    "//:harness_opencode_arm64_deployment",
    "//:libharness_linux_aarch64_musl",
    "//:libmcp_linux_aarch64_musl",
    "//:libmcp_opencode",
  ]);
});

test("planReleaseBuild bootstraps workspace_status only when missing", () => {
  const root = fixtureRoot();
  assert.equal(needsWorkspaceStatusBootstrap(root), true);
  const first = planReleaseBuild(root);
  assert.deepEqual(
    first.map((step) => step.key),
    ["bootstrap-workspace-status", "build"],
  );
  assert.deepEqual(first[0].args, [
    "build",
    "--workspace_status_command=/bin/true",
    "//third_party/workspace-tools:workspace_status",
  ]);
  assert.deepEqual(first[1].args, [
    "build",
    "--config=release",
    "--remote_download_outputs=toplevel",
    "--jobs=1",
    ...RELEASE_TARGETS,
  ]);

  addWorkspaceStatus(root);
  assert.equal(needsWorkspaceStatusBootstrap(root), false);
  const second = planReleaseBuild(root);
  assert.deepEqual(second.map((step) => step.key), ["build"]);
  assert.deepEqual(second[0].args, first[1].args);
});

test("planReleasePublish builds first and then publishes with the release config", () => {
  const root = fixtureRoot();
  addWorkspaceStatus(root);
  const plan = planReleasePublish(root);
  assert.deepEqual(plan.map((step) => step.key), ["build", "publish"]);
  assert.deepEqual(plan[plan.length - 1].args, [
    "run",
    "--config=release",
    "--jobs=1",
    "//:publish",
  ]);
});

test("findRepoRoot walks up to the repository root", () => {
  const root = fixtureRoot();
  mkdirSync(path.join(root, ".git"), { recursive: true });
  writeFileSync(path.join(root, "MODULE.bazel"), "");
  const nested = path.join(root, "a", "b");
  mkdirSync(nested, { recursive: true });
  assert.equal(findRepoRoot(nested), root);
});
