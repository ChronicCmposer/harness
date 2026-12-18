---
name: save-youtube-playlist
description: Create, populate, or extend a private/unlisted/public YouTube playlist via the YouTube Data API v3 using stored OAuth credentials. Use when the user asks to save videos to a YouTube playlist, make a dated "watch playlist", add video IDs or URLs to My YouTube account, or script playlist creation. Handles one-time OAuth consent, token refresh, retries, and quota accounting.
---

# save-youtube-playlist

Writes to a real YouTube account with the Data API v3. Read-only tools
(`yt-dlp`, the `video-search` skill) cannot create playlists; this skill can.

## Layout

| Item | Path |
| --- | --- |
| This script | `<skill-dir>/save_playlist.py` |
| OAuth client secret | `/data/save-youtube-playlist/client-secret.json` |
| Refresh token | `/data/save-youtube-playlist/token.json` (mode 600) |
| Pending consent | `/data/save-youtube-playlist/pending.json` (mode 600, transient) |

Credentials deliberately live outside the skill so the skill can be edited,
shared, or reinstalled without touching them. Override the credential directory
with `SAVE_YT_CONFIG=/some/dir` if a different account/credentials are needed.

Run everything with `python3`. Standard library only — no pip.

## Prerequisites (once per Google Cloud project)

1. **YouTube Data API v3 enabled** in the project.
2. **OAuth client ID, type "Desktop app"**, JSON saved as
   `/data/save-youtube-playlist/client-secret.json`. Must contain the
   `installed` section and a `http://localhost` redirect URI.
3. **Consent screen in Testing mode**: add the target Google account under
   *OAuth consent screen → Audience → Test users*. Without this, consent fails
   with `403 access_denied` / `flowName=GeneralOAuthFlow`.
4. Requested scope is only `https://www.googleapis.com/auth/youtube`.

## Auth (once; re-run if the token expires)

```bash
python3 <skill-dir>/save_playlist.py auth
```

- Prints a consent URL and listens on `127.0.0.1:8765` (port via `--port`).
- A browser on the same host redirects back automatically.
- A browser on another host cannot reach the listener: after approving, copy the
  failed `http://localhost:8765/?...` URL and either paste it at the prompt or
  finish out-of-band with
  `save_playlist.py auth --redirect-url '<that URL>'`. The state and PKCE
  verifier are persisted in `pending.json`, so the finishing command may run in a
  different process or session. A pasted URL is single-use and short-lived
  (~10 minutes).
- `--no-pkce` omits PKCE; only useful if the verifier was lost (a code from a
  PKCE flow cannot be exchanged without `pending.json`).

Success writes `token.json` and prints the path. Refresh tokens issued while the
app is in Testing mode expire after 7 days; just re-run `auth`.

In the container, run `auth --no-browser` (or open the printed URL elsewhere) and
paste the failed `http://localhost:8765/?...` URL at the prompt, or finish with
`--redirect-url`. Credentials persist under `/data/save-youtube-playlist` (or the
`SAVE_YT_CONFIG` override); never commit them to the repository.

## Create a playlist

```bash
python3 <skill-dir>/save_playlist.py create \
  --title "True Crime — $(date +%F)" \
  --privacy private \
  --videos ID1,ID2,ID3
```

- `--privacy`: `private` (default) | `unlisted` | `public`.
- `--title`: defaults to `True Crime — <today>`; change it for other topics.
- `--description`: optional.
- `--videos`: comma-separated IDs in playlist order; defaults to the true-crime
  set `C2VnSa7TScg,aWhbPX0k7HM,_HN_jYGhvPc,qJ0HDdy1nbI`.
- `--dry-run`: prints the exact playlist payload and order, needs no token.
- **Not idempotent**: every run creates a new playlist. To extend or repair an
  existing one use `add`.

## Add to an existing playlist

```bash
python3 <skill-dir>/save_playlist.py add \
  --playlist-id PLa52KfRP2j4A --videos ID4,ID5
```

Appends at position 0,1,… (YouTube has no "append" position; omitting
`position` also appends at the end). Duplicate videos are allowed by the API —
check `playlistItems.list` first if idempotency matters.

## Verify

```bash
python3 - <<'PY'
import json, urllib.parse, urllib.request
tok = json.load(open("/data/save-youtube-playlist/token.json"))["access_token"]
url = "https://www.googleapis.com/youtube/v3/playlistItems?" + urllib.parse.urlencode(
    {"part": "snippet", "maxResults": 50, "playlistId": "PLAYLIST_ID"})
r = urllib.request.Request(url); r.add_header("Authorization", "Bearer " + tok)
for i in json.load(urllib.request.urlopen(r))["items"]:
    print(i["snippet"]["position"], i["snippet"]["title"])
PY
```

## Errors and remedies

| Error | Cause | Fix |
| --- | --- | --- |
| `403 access_denied`, `GeneralOAuthFlow` | account not a test user, or consent denied | add test user (prereq 3), retry and click Allow |
| `400 invalid_grant`, `Missing code verifier` | PKCE code exchanged without `pending.json` verifier | re-run `auth` for a fresh URL |
| `400 invalid_grant`, `Bad Request` on refresh | token revoked/expired (7-day test mode) | re-run `auth` |
| `403 accessNotConfigured` | API not enabled for the project | enable YouTube Data API v3 |
| `409 ABORTED` / `SERVICE_UNAVAILABLE` | transient YouTube backend | already retried with backoff; re-run `add` if it still fails |
| `403 quotaExceeded` | daily quota spent | wait until midnight Pacific, or use another project |

## Quota

`playlists.insert` = 50 units, `playlistItems.insert` = 50 units each. A
5-video playlist costs ~300 of the 10,000 daily units.

## Notes

- "Watch Later" is not reliably writable through the API; create a separate
  playlist instead.
- API-created playlists appear immediately in the account and can be deleted
  from YouTube Studio; there is no delete helper here.
- Never commit or copy the client secret or token; they are per-account secrets.
