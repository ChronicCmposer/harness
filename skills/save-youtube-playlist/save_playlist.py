#!/usr/bin/env python3
"""Create a private dated YouTube playlist from a list of video IDs.

Two subcommands:
  auth    one-time OAuth consent, stores a refresh token at token.json (0600)
  create  creates the playlist and inserts the videos

Only the YouTube Data API v3 scope is requested. No third-party packages.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import http.server
import json
import os
import re
import secrets
import select
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import webbrowser
from dataclasses import dataclass
from datetime import date
from pathlib import Path

API = "https://www.googleapis.com/youtube/v3"
SCOPE = "https://www.googleapis.com/auth/youtube"
CONFIG_DIR = Path(os.environ.get("SAVE_YT_CONFIG", "/data/save-youtube-playlist")).expanduser()
DEFAULT_CLIENT_SECRET = CONFIG_DIR / "client-secret.json"
TOKEN_PATH = CONFIG_DIR / "token.json"

DEFAULT_TITLE = f"True Crime — {date.today().isoformat()}"
DEFAULT_VIDEOS = ["C2VnSa7TScg", "aWhbPX0k7HM", "_HN_jYGhvPc", "qJ0HDdy1nbI"]


@dataclass(frozen=True)
class OAuthClient:
    client_id: str
    client_secret: str
    auth_uri: str
    token_uri: str


@dataclass(frozen=True)
class Token:
    refresh_token: str
    access_token: str
    expires_at: float

    @property
    def is_fresh(self) -> bool:
        return bool(self.access_token) and time.time() < self.expires_at - 60


class ApiError(RuntimeError):
    pass


_SECRET_PATTERNS = (
    (r"(?i)([?&]key=)[^&\s\"']+", r"\1[REDACTED]"),
    (r"(?i)(X-Goog-Api-Key\s*:\s*)\S+", r"\1[REDACTED]"),
    (r"(?i)(Authorization\s*:\s*)(?:Bearer\s+)?\S+", r"\1[REDACTED]"),
    (r"(?i)(\"?(?:access_token|refresh_token|client_secret|api_key|id_token|key)\"?\s*[:=]\s*\"?)[^\"\s,}]+",
     r"\1[REDACTED]"),
)


def _scrub(text: str) -> str:
    """Redact API keys, OAuth tokens, and client secrets from error text."""
    scrubbed = str(text)
    for pattern, replacement in _SECRET_PATTERNS:
        scrubbed = re.sub(pattern, replacement, scrubbed)
    return scrubbed


def load_client(path: Path) -> OAuthClient:
    if not path.is_file():
        raise SystemExit(f"client secret not found: {path}")
    raw = json.loads(path.read_text())
    section = raw.get("installed") or raw.get("web")
    if not section:
        raise SystemExit(f"no 'installed' or 'web' section in {path}")
    return OAuthClient(
        client_id=section["client_id"],
        client_secret=section["client_secret"],
        auth_uri=section.get("auth_uri", "https://accounts.google.com/o/oauth2/v2/auth"),
        token_uri=section.get("token_uri", "https://oauth2.googleapis.com/token"),
    )


def load_token(path: Path) -> Token:
    if not path.is_file():
        raise SystemExit(f"no token at {path}; run: {Path(__file__).name} auth")
    raw = json.loads(path.read_text())
    return Token(
        refresh_token=raw["refresh_token"],
        access_token=raw.get("access_token", ""),
        expires_at=float(raw.get("expires_at", 0)),
    )


def write_private(path: Path, content: str) -> None:
    """Atomically replace *path* with *content*, readable only by the owner."""
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary_name = tempfile.mkstemp(
        dir=path.parent, prefix=f".{path.name}.", suffix=".tmp"
    )
    try:
        os.chmod(temporary_name, 0o600)
        with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
            handle.write(content)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary_name, path)
    except BaseException:
        try:
            os.close(descriptor)
        except OSError:
            pass
        try:
            os.unlink(temporary_name)
        except OSError:
            pass
        raise


def save_token(path: Path, token: Token) -> None:
    payload = {
        "refresh_token": token.refresh_token,
        "access_token": token.access_token,
        "expires_at": token.expires_at,
    }
    write_private(path, json.dumps(payload, indent=2) + "\n")


def post_form(url: str, fields: dict[str, str]) -> dict:
    body = urllib.parse.urlencode(fields).encode()
    request = urllib.request.Request(url, data=body, method="POST")
    request.add_header("Content-Type", "application/x-www-form-urlencoded")
    return read_json(request)


def read_json(request: urllib.request.Request) -> dict:
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return json.loads(response.read() or b"{}")
    except urllib.error.HTTPError as error:
        detail = _scrub(error.read().decode(errors="replace")[:800])
        raise ApiError(f"HTTP {error.code} {error.reason}: {detail}") from error


RETRYABLE = {409, 429, 500, 502, 503, 504}


def api(token: str, method: str, path: str, query: dict[str, str], body: dict | None, attempts: int = 4) -> dict:
    url = f"{API}/{path}?{urllib.parse.urlencode(query)}"
    data = json.dumps(body).encode() if body is not None else None
    for attempt in range(1, attempts + 1):
        request = urllib.request.Request(url, data=data, method=method)
        request.add_header("Authorization", f"Bearer {token}")
        request.add_header("Content-Type", "application/json")
        try:
            return read_json(request)
        except ApiError as error:
            code = int(str(error).split()[1]) if str(error).startswith("HTTP ") else 0
            if code not in RETRYABLE or attempt == attempts:
                raise
            time.sleep(2 ** attempt)
    raise AssertionError("unreachable")


def refresh_access_token(client: OAuthClient, token: Token) -> Token:
    granted = post_form(
        client.token_uri,
        {
            "grant_type": "refresh_token",
            "refresh_token": token.refresh_token,
            "client_id": client.client_id,
            "client_secret": client.client_secret,
        },
    )
    if "access_token" not in granted:
        keys = ", ".join(sorted(granted)) if isinstance(granted, dict) else "none"
        raise ApiError(f"refresh failed: response missing access_token (keys: {keys})")
    return Token(
        refresh_token=granted.get("refresh_token", token.refresh_token),
        access_token=granted["access_token"],
        expires_at=time.time() + float(granted.get("expires_in", 3600)),
    )


def access_token(client: OAuthClient, token: Token) -> str:
    if token.is_fresh:
        return token.access_token
    refreshed = refresh_access_token(client, token)
    save_token(TOKEN_PATH, refreshed)
    return refreshed.access_token


class CodeCatcher(http.server.BaseHTTPRequestHandler):
    """Captures the OAuth redirect once and answers with a tiny confirmation page."""

    result: dict[str, str] = {}
    done = threading.Event()

    def do_GET(self) -> None:  # noqa: N802 - stdlib naming
        query = urllib.parse.parse_qs(urllib.parse.urlparse(self.path).query)
        CodeCatcher.result = {key: value[0] for key, value in query.items()}
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(b"<h2>Authorization received. You can close this tab.</h2>")
        CodeCatcher.done.set()

    def log_message(self, format: str, *args) -> None:
        pass


def parse_redirect(raw: str) -> dict[str, str]:
    query = urllib.parse.parse_qs(urllib.parse.urlparse(raw).query)
    return {key: value[0] for key, value in query.items()}


def wait_for_redirect(redirect_uri: str, port: int, timeout: float) -> dict[str, str]:
    """Capture the OAuth redirect from the loopback listener or a pasted URL.

    A browser on another machine cannot reach this listener, so the user may
    paste the address bar contents after consent; both paths feed the same parser.
    """
    server = http.server.HTTPServer(("127.0.0.1", port), CodeCatcher)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    stdin_open = sys.stdin is not None and sys.stdin.isatty()
    print(f"Waiting for the redirect on {redirect_uri}. If your browser runs on another machine, paste the")
    print("full http://localhost:... URL here and press Enter (or tunnel: ssh -L "
          f"{port}:localhost:{port}).", flush=True)
    deadline = time.time() + timeout
    try:
        while time.time() < deadline:
            if CodeCatcher.done.is_set():
                return CodeCatcher.result
            if stdin_open and select.select([sys.stdin], [], [], 1.0)[0]:
                pasted = sys.stdin.readline().strip()
                if pasted:
                    return parse_redirect(pasted)
                stdin_open = False
            else:
                time.sleep(0.2)
        return CodeCatcher.result
    finally:
        server.shutdown()
        server.server_close()


PENDING_PATH = CONFIG_DIR / "pending.json"


def save_pending(state: str, verifier: str | None, redirect_uri: str) -> None:
    write_private(
        PENDING_PATH,
        json.dumps({"state": state, "verifier": verifier, "redirect_uri": redirect_uri}) + "\n",
    )


def load_pending() -> dict:
    if not PENDING_PATH.is_file():
        raise SystemExit("no pending authorization; run: save_playlist.py auth to get a fresh URL")
    return json.loads(PENDING_PATH.read_text())


def exchange_code(client: OAuthClient, code: str, verifier: str | None, redirect_uri: str) -> None:
    fields = {
        "grant_type": "authorization_code",
        "code": code,
        "client_id": client.client_id,
        "client_secret": client.client_secret,
        "redirect_uri": redirect_uri,
    }
    if verifier:
        fields["code_verifier"] = verifier
    granted = post_form(client.token_uri, fields)
    if "refresh_token" not in granted:
        raise SystemExit(
            "no refresh_token returned; revoke the app at "
            "https://myaccount.google.com/permissions and retry"
        )
    save_token(
        TOKEN_PATH,
        Token(
            refresh_token=granted["refresh_token"],
            access_token=granted.get("access_token", ""),
            expires_at=time.time() + float(granted.get("expires_in", 3600)),
        ),
    )
    PENDING_PATH.unlink(missing_ok=True)
    print(f"Token stored at {TOKEN_PATH} (mode 600). Run: save_playlist.py create")


def finish_from_redirect(client: OAuthClient, raw: str) -> None:
    pending = load_pending()
    captured = parse_redirect(raw)
    if captured.get("error"):
        raise SystemExit(f"consent failed: {captured['error']}")
    if captured.get("state") != pending["state"]:
        raise SystemExit("state mismatch: this URL belongs to a different auth run")
    code = captured.get("code")
    if not code:
        raise SystemExit("redirect had no code parameter")
    exchange_code(client, code, pending.get("verifier"), pending["redirect_uri"])


def cmd_auth(args: argparse.Namespace) -> int:
    client = load_client(args.client_secret)
    if args.redirect_url:
        finish_from_redirect(client, args.redirect_url)
        return 0

    redirect_uri = f"http://localhost:{args.port}"
    verifier = None if args.no_pkce else secrets.token_urlsafe(64)
    params = {
        "client_id": client.client_id,
        "redirect_uri": redirect_uri,
        "response_type": "code",
        "scope": SCOPE,
        "access_type": "offline",
        "prompt": "consent",
        "state": secrets.token_urlsafe(16),
    }
    if verifier:
        params["code_challenge"] = (
            base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
        )
        params["code_challenge_method"] = "S256"
    save_pending(params["state"], verifier, redirect_uri)

    url = client.auth_uri + "?" + urllib.parse.urlencode(params)
    print("Open this URL in a browser signed in to the target YouTube account:\n")
    print(url + "\n")
    if not args.no_browser:
        webbrowser.open(url)
    captured = wait_for_redirect(redirect_uri, args.port, args.timeout)
    if not captured:
        raise SystemExit(
            "no code captured; rerun with the same URL after approving, then: "
            "save_playlist.py auth --redirect-url '<the failed localhost URL>'"
        )
    if captured.get("error"):
        raise SystemExit(f"consent failed: {captured['error']}")
    if captured.get("state") != params["state"]:
        raise SystemExit("state mismatch; restart the auth command")
    code = captured.get("code")
    if not code:
        raise SystemExit("redirect had no code parameter")
    exchange_code(client, code, verifier, redirect_uri)
    return 0


def cmd_create(args: argparse.Namespace) -> int:
    videos = [video_id.strip() for video_id in args.videos.split(",") if video_id.strip()]
    if not videos:
        raise SystemExit("no video IDs given")

    playlist_body = {
        "snippet": {"title": args.title, "description": args.description},
        "status": {"privacyStatus": args.privacy},
    }
    if args.dry_run:
        print("DRY RUN — would create playlist:")
        print(json.dumps(playlist_body, indent=2, ensure_ascii=False))
        print("then insert, in order:", ", ".join(videos))
        return 0

    client = load_client(args.client_secret)
    token = access_token(client, load_token(TOKEN_PATH))
    playlist = api(token, "POST", "playlists", {"part": "snippet,status"}, playlist_body)
    playlist_id = playlist["id"]
    print(f"created playlist {playlist_id} ({args.privacy}): {args.title}")
    insert_videos(token, playlist_id, videos, 0)
    print(f"\nhttps://www.youtube.com/playlist?list={playlist_id}")
    return 0


def insert_videos(token: str, playlist_id: str, videos: list[str], first_position: int) -> int:
    """Append videos and return the next free position. Re-running is safe-ish:
    YouTube allows duplicates, so callers must pass only videos still missing."""
    position = first_position
    for video_id in videos:
        item = api(
            token,
            "POST",
            "playlistItems",
            {"part": "snippet"},
            {
                "snippet": {
                    "playlistId": playlist_id,
                    "resourceId": {"kind": "youtube#video", "videoId": video_id},
                    "position": position,
                }
            },
        )
        print(f"  added {video_id} at position {position} -> {item.get('id', '?')}")
        position += 1
    return position


def cmd_add(args: argparse.Namespace) -> int:
    videos = [video_id.strip() for video_id in args.videos.split(",") if video_id.strip()]
    if not videos:
        raise SystemExit("no video IDs given")
    client = load_client(args.client_secret)
    token = access_token(client, load_token(TOKEN_PATH))
    insert_videos(token, args.playlist_id, videos, 0)
    print(f"\nhttps://www.youtube.com/playlist?list={args.playlist_id}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--client-secret", type=Path, default=DEFAULT_CLIENT_SECRET)
    sub = parser.add_subparsers(dest="command", required=True)

    auth = sub.add_parser("auth", help="one-time OAuth consent")
    auth.add_argument("--port", type=int, default=8765)
    auth.add_argument("--timeout", type=float, default=300)
    auth.add_argument("--no-browser", action="store_true")
    auth.add_argument("--no-pkce", action="store_true", help="omit PKCE (allows finishing from a pasted URL)")
    auth.add_argument("--redirect-url", help="finish auth from a pasted redirect URL")
    auth.set_defaults(func=cmd_auth)

    create = sub.add_parser("create", help="create the playlist")
    create.add_argument("--title", default=DEFAULT_TITLE)
    create.add_argument("--description", default="True crime picks published 2026-11-04 to 2026-11-18.")
    create.add_argument("--privacy", choices=["private", "unlisted", "public"], default="private")
    create.add_argument("--videos", default=",".join(DEFAULT_VIDEOS), help="comma-separated video IDs, in order")
    create.add_argument("--dry-run", action="store_true")
    create.set_defaults(func=cmd_create)

    add = sub.add_parser("add", help="append videos to an existing playlist")
    add.add_argument("--playlist-id", required=True)
    add.add_argument("--videos", required=True, help="comma-separated video IDs, in order")
    add.set_defaults(func=cmd_add)

    args = parser.parse_args()
    try:
        return args.func(args)
    except ApiError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
