# Size Tracking — Strip all non-stripped ELF files in the Harness OpenCode image

Baseline captured on 2026-12-23 at `git rev-parse HEAD` `ed7db13931ba`, from the current built `//core:opencode_image` layers. No source edits had been made when these sizes were recorded.

## Before (baseline)

### Image artifacts

| Artifact | Bytes |
|----------|------:|
| `core/opencode_tarball/tarball.tar` | 204,967,424 |
| `core/opencode_rootfs.tar.gz` | 169,254,559 |
| `core/rootfs_base.tar` | 79,872,000 |
| `third_party/cpython/cpython_runtime_tar.tar` | 35,614,720 |
| `third_party/licenses/licenses_tar.tar` | 92,160 |

### ELF summary

| Classification | Count | Bytes |
|----------------|------:|------:|
| Non-stripped (target of this plan) | 18 | 314,762,000 |
| Already stripped | 17 | 69,350,288 |
| All ELF files | 35 | 384,112,288 |

### Target non-stripped ELF files (18)

| Image path | Bytes |
|------------|------:|
| `/bin/bash` | 1,894,368 |
| `/bin/bun` (built from `bun_wrapper`) | 25,544 |
| `/bin/busybox` | 2,479,128 |
| `/bin/entrypoint` | 97,672 |
| `/bin/file` | 431,320 |
| `/bin/git` | 6,443,752 |
| `/bin/git-remote-http` | 10,243,008 |
| `/bin/jq` | 1,315,344 |
| `/bin/opencode` | 265,145,336 |
| `/bin/opencode-shell` | 15,704 |
| `/bin/scp` | 456,984 |
| `/bin/sftp` | 445,648 |
| `/bin/ssh` | 5,634,008 |
| `/bin/ssh-add` | 4,927,424 |
| `/bin/ssh-agent` | 4,873,128 |
| `/bin/ssh-keygen` | 5,023,640 |
| `/bin/ssh-keyscan` | 5,148,160 |
| `/lib/aarch64-linux-gnu/libz.so.1` | 161,832 |
| **Total** | **314,762,000** |

## After (measured 2026-12-23 during Phase 5)

Measurements are from rebuilt `//core:opencode_image`, `//core:opencode_tarball` (`//core:opencode_image_tar_file`), `//core:opencode_rootfs`, `//core:rootfs_base`, `//third_party/cpython:cpython_runtime_tar`, and `//third_party/licenses:licenses_tar`.

### Image artifacts

| Artifact | Before | After | Delta |
|----------|-------:|------:|------:|
| `core/opencode_tarball/tarball.tar` | 204,967,424 | 202,895,872 | -2,071,552 |
| `core/opencode_rootfs.tar.gz` | 169,254,559 | 167,182,851 | -2,071,708 |
| `core/rootfs_base.tar` | 79,872,000 | 71,639,040 | -8,232,960 |
| `third_party/cpython/cpython_runtime_tar.tar` | 35,614,720 | 35,614,720 | 0 |
| `third_party/licenses/licenses_tar.tar` | 92,160 | 92,160 | 0 |

### ELF summary

| Classification | Count | Bytes |
|----------------|------:|------:|
| Previously non-stripped (now stripped) | 18 | 306,418,264 |
| Already stripped (unchanged) | 17 | 69,350,288 |
| All ELF files | 35 | 375,768,552 |

### Target non-stripped ELF files (18)

| Image path | Before | After | Delta |
|------------|-------:|------:|------:|
| `/bin/bash` | 1,894,368 | 1,627,416 | -266,952 |
| `/bin/bun` | 25,544 | 15,736 | -9,808 |
| `/bin/busybox` | 2,479,128 | 2,107,952 | -371,176 |
| `/bin/entrypoint` | 97,672 | 67,656 | -30,016 |
| `/bin/file` | 431,320 | 358,568 | -72,752 |
| `/bin/git` | 6,443,752 | 5,617,536 | -826,216 |
| `/bin/git-remote-http` | 10,243,008 | 8,651,248 | -1,591,760 |
| `/bin/jq` | 1,315,344 | 1,166,920 | -148,424 |
| `/bin/opencode` | 265,145,336 | 265,095,624 | -49,712 |
| `/bin/opencode-shell` | 15,704 | 8,920 | -6,784 |
| `/bin/scp` | 456,984 | 365,120 | -91,864 |
| `/bin/sftp` | 445,648 | 356,600 | -89,048 |
| `/bin/ssh` | 5,634,008 | 4,636,912 | -997,096 |
| `/bin/ssh-add` | 4,927,424 | 3,987,520 | -939,904 |
| `/bin/ssh-agent` | 4,873,128 | 3,938,736 | -934,392 |
| `/bin/ssh-keygen` | 5,023,640 | 4,075,752 | -947,888 |
| `/bin/ssh-keyscan` | 5,148,160 | 4,188,712 | -959,448 |
| `/lib/aarch64-linux-gnu/libz.so.1` | 161,832 | 151,336 | -10,496 |
| **Total** | **314,762,000** | **306,418,264** | **-8,343,736** |
