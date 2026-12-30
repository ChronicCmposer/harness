# Third-party notices: busybox

This package source-vendors the BusyBox source tree from
[`git.busybox.net/busybox`](https://git.busybox.net/busybox) at the release
pinned in `pin.json`.

## License

BusyBox is distributed under the GNU General Public License, version 2 only
(GPL-2.0-only). The full text is in `LICENSE`, copied verbatim from the root of
the upstream source archive.

## Bundled third-party components

The BusyBox source tree includes one separately-sourced, differently-licensed
third-party component:

- The bzip2 applet under `archival/libarchive/bz/`, based on lightly-modified
  bzip2 source distributed under a BSD-style license. The text is at
  `archival/libarchive/bz/LICENSE`.

Individual files in the BusyBox tree may also carry their own GPLv2-or-later or
public-domain terms, as indicated by their file headers. These are part of the
BusyBox project itself rather than separate third-party components.

Their license terms live in the upstream source tree and upstream is
authoritative for them. This package does not separately restate those per-file
terms; consult the corresponding files in the extracted BusyBox source archive
for the exact wording.
