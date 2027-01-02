import { existsSync } from "node:fs";
import path from "node:path";

export interface PlanStep {
  key: string;
  label: string;
  command: string;
  args: string[];
  allowFailure?: boolean;
}

export const RELEASE_TARGETS = [
  "//:harness_opencode_arm64_deployment",
  "//:libharness_linux_aarch64_musl",
  "//:libmcp_linux_aarch64_musl",
  "//:libmcp_opencode",
];

export const RELEASE_CONFIG = "release";

export function workspaceStatusBinary(root: string): string {
  return path.join(
    root,
    "bazel-bin",
    "third_party",
    "workspace-tools",
    "workspace_status",
  );
}

export function needsWorkspaceStatusBootstrap(root: string): boolean {
  return !existsSync(workspaceStatusBinary(root));
}

export function planBump(level: "major" | "minor" | "patch" = "patch"): PlanStep[] {
  return [
    {
      key: "bump",
      label: `bump version (${level})`,
      command: "bazel",
      args: ["run", "//:bump_version", "--", level],
    },
  ];
}

export function planReleaseBuild(root: string): PlanStep[] {
  const steps: PlanStep[] = [];
  if (needsWorkspaceStatusBootstrap(root)) {
    steps.push({
      key: "bootstrap-workspace-status",
      label: "bootstrap workspace_status",
      command: "bazel",
      args: [
        "build",
        "--workspace_status_command=/bin/true",
        "//third_party/workspace-tools:workspace_status",
      ],
    });
  }
  steps.push({
    key: "build",
    label: "build release archives",
    command: "bazel",
    args: [
      "build",
      `--config=${RELEASE_CONFIG}`,
      "--remote_download_outputs=toplevel",
      "--jobs=1",
      ...RELEASE_TARGETS,
    ],
  });
  return steps;
}

export function planReleasePublish(root: string): PlanStep[] {
  const steps = planReleaseBuild(root);
  steps.push({
    key: "publish",
    label: "publish release archives",
    command: "bazel",
    args: ["run", `--config=${RELEASE_CONFIG}`, "--jobs=1", "//:publish"],
  });
  return steps;
}

export function findRepoRoot(start: string): string {
  let current = path.resolve(start);
  for (;;) {
    if (
      existsSync(path.join(current, ".git")) &&
      existsSync(path.join(current, "MODULE.bazel"))
    ) {
      return current;
    }
    const parent = path.dirname(current);
    if (parent === current) break;
    current = parent;
  }
  current = path.resolve(start);
  for (;;) {
    if (existsSync(path.join(current, ".git"))) return current;
    const parent = path.dirname(current);
    if (parent === current) break;
    current = parent;
  }
  return path.resolve(start);
}
