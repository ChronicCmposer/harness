---
lane: w4-core
wave: 4
attempt: 1
status: complete
assumptions: Both application images share one rootfs_base tar and differ only by their own binary plus /bin/entrypoint; the contract's rootfs list does not name any other executable, so git/curl/etc. are intentionally not shipped. The applet list is a committed static snapshot of the pinned busybox `busybox --list` (404 applets, no sh) because the lane glob forbids a genrule. The deepseek-harness wheel declares an `-rg` companion and linux-arm64/downloads.json as native_binary data in the generated external BUILD, whose package visibility is private; shipping them beside /bin/harness would require editing third_party/deepseek-harness (outside this lane's globs), so the harness image ships only /bin/harness, which satisfies the contract's rootfs/config criteria. The C entrypoint passes the container argv unchanged, so the exec'd program sees argv[0]="/bin/entrypoint". The `oci_load` targets are the rules_oci tarball equivalents; their .tar is in the +tarball output group.
confidence: high
started: 2026-12-07T08:30:00Z
finished: 2026-12-07T08:45:00Z
timestamp: 2026-12-07T08:45:00Z
---
## Evidence
- inbox: empty (drained; inbox/w4-core contains no files)
- produced: core/BUILD.bazel core/opencode_entrypoint.c core/harness_entrypoint.c
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build --jobs=4 //core:all -> exit 0 (13 targets, 4899 actions)
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build --jobs=4 //core:opencode_image //core:harness_image //core:opencode_tarball //core:harness_tarball --output_groups=+tarball -> exit 0 (opencode_tarball/tarball.tar and harness_tarball/tarball.tar produced)
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build --jobs=4 //... -> exit 0 (54 targets)
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core test --jobs=4 //third_party/... -> exit 0 (Executed 0 out of 18 tests: 18 tests pass)
- rootfs symlinks: tar -tvf opencode_rootfs.tar -> 404 entries "bin/<applet> -> /bin/busybox" (e.g. "bin/ls -> /bin/busybox"); "bin/sh -> /bin/bash"; grep for "bin/sh -> /bin/busybox" -> none
- rootfs bin: tar -tvf opencode_rootfs.tar -> "-r-xr-xr-x bin/bash", "bin/busybox", "bin/opencode", "bin/entrypoint"; harness_rootfs.tar -> "bin/harness" and "bin/entrypoint" (all 0555, statically linked aarch64)
- rootfs etc/tmp: tar -tvf opencode_rootfs.tar -> "etc/passwd" 0644, "etc/group" 0644, "etc/ssl/certs/ca-certificates.crt" 0644 (201153 bytes), "tmp/" mode 1777 (drwxrwxrwt)
- oci opencode: opencode_image config blob -> Entrypoint ["/bin/entrypoint"], Cmd absent, architecture "arm64", os "linux"
- oci harness: harness_image config blob -> Entrypoint ["/bin/entrypoint"], Cmd absent, architecture "arm64", os "linux"
- oci tarball: docker manifest.json RepoTags ["harness/opencode:latest"], config blob Entrypoint ["/bin/entrypoint"], Cmd absent, architecture "arm64", os "linux"
- entrypoint exec path: file -> "ELF 64-bit LSB executable, ARM aarch64 ... statically linked"; strings -> "/bin/opencode" (opencode), "/bin/harness" (harness); direct run with host targets absent -> stderr "opencode_entrypoint: execve /bin/opencode failed", exit 127; "harness_entrypoint: execve /bin/harness failed", exit 127
- disconfirming: The harness -rg companion and linux-arm64/downloads.json are not in the harness image (Bazel visibility error when referenced directly; fixing needs a third_party/deepseek-harness edit outside the lane globs). The images were not launched as containers (no runtime on host); layout and OCI config were verified from the built OCI layout and docker tarball.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //core:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build --jobs=4 //core:all | 0 |
| //core:opencode_image | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build //core:opencode_image | 0 |
| //core:harness_image | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build //core:harness_image | 0 |
| //core:opencode_tarball | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build //core:opencode_tarball --output_groups=+tarball | 0 |
| //core:harness_tarball | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build //core:harness_tarball --output_groups=+tarball | 0 |
| //... | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core build --jobs=4 //... | 0 |
| //third_party/... | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w4-core test --jobs=4 //third_party/... | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
