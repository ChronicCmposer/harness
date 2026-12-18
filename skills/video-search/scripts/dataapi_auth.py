"""Credential resolution for the YouTube Data API pathways (design §3, §5.1).

Reuses ``save-youtube-playlist``'s token *shape* (``token-v1``) without importing
its module. Only ``dataapi._scrub`` is imported from the sibling client module;
every warning and error body is scrubbed before it reaches stderr.
"""
import fcntl
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

from dataapi import _scrub

TOKEN_SCHEMA = "token-v1"
TOKEN_TIMEOUT_SECONDS = 60
REFRESH_MARGIN_SECONDS = 60
DEFAULT_TOKEN_URI = "https://oauth2.googleapis.com/token"


class AuthError(Exception):
    """A credential/config failure. ``str()`` never leaks a secret."""

    def __init__(self, code, message):
        self.code = str(code)
        self.message = _scrub(str(message))
        super().__init__(self.message)

    def __str__(self):
        return _scrub(f"{self.code}: {self.message}")


def _warn(message):
    print(f"video-search: WARNING: {_scrub(str(message))}", file=sys.stderr)


def token_transport(request, timeout):
    """Wrap ``urllib.request.urlopen``; tests patch this module-level seam."""
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.status, response.headers, response.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as error:
        body = error.read().decode("utf-8", "replace")
        return error.code, error.headers, body


def _config_dir():
    return os.path.expanduser(
        os.environ.get("SAVE_YT_CONFIG") or "/data/save-youtube-playlist")


def _token_path():
    override = os.environ.get("VIDEO_SEARCH_DATAAPI_OAUTH_TOKEN")
    return override or os.path.join(_config_dir(), "token.json")


def _client_path():
    override = os.environ.get("VIDEO_SEARCH_DATAAPI_OAUTH_CLIENT")
    return override or os.path.join(_config_dir(), "client-secret.json")


def _enforce_mode(path):
    try:
        mode = os.stat(path).st_mode & 0o777
    except OSError:
        return
    if mode & 0o077:
        _warn(f"{path} is accessible by group/other (mode {mode:o}); expected 0600")


def _read_json(path, label):
    try:
        with open(path, "r", encoding="utf-8") as handle:
            return json.load(handle)
    except FileNotFoundError as error:
        raise AuthError(f"missing_{label}", f"{label} not found: {path}") from error
    except OSError as error:
        raise AuthError(f"unreadable_{label}", f"cannot read {label} {path}: {error}") from error
    except json.JSONDecodeError as error:
        raise AuthError(f"invalid_{label}", f"{label} {path} is not valid JSON: {error}") from error


def load_api_key():
    """Return the configured API key, or None when absent/blank."""
    value = os.environ.get("VIDEO_SEARCH_DATAAPI_KEY")
    if value is None:
        return None
    value = value.strip()
    return value or None


def _read_token():
    path = _token_path()
    _enforce_mode(path)
    token = _read_json(path, "token")
    if not isinstance(token, dict):
        raise AuthError("invalid_token", f"token {path} is not a JSON object")
    if not isinstance(token.get("refresh_token"), str) or not token.get("refresh_token"):
        raise AuthError("invalid_token", f"token {path} lacks a refresh_token")
    return token


def _read_client():
    path = _client_path()
    _enforce_mode(path)
    client = _read_json(path, "client_secret")
    if not isinstance(client, dict):
        raise AuthError("invalid_client", f"client secret {path} is not a JSON object")
    section = client.get("installed") or client.get("web")
    if not isinstance(section, dict):
        raise AuthError("invalid_client", f"client secret {path} lacks installed/web")
    return section


def _token_error(body):
    data = None
    try:
        data = json.loads(body) if body else None
    except (ValueError, TypeError):
        data = None
    if isinstance(data, dict):
        code = data.get("error") or "token_refresh"
        description = data.get("error_description") or data.get("error") or ""
        return str(code), _scrub(str(description))
    return "token_refresh", _scrub(str(body or "token refresh failed"))


def _persist(token, path):
    """Atomically replace ``token.json`` with mode 0600 under an exclusive lock."""
    lock_path = f"{path}.lock"
    lock_fd = None
    try:
        lock_fd = os.open(lock_path, os.O_CREAT | os.O_RDWR, 0o600)
        fcntl.flock(lock_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError as error:
        if lock_fd is not None:
            os.close(lock_fd)
        _warn(f"token lock unavailable ({error}); keeping refreshed token in memory")
        return False
    temporary = f"{path}.tmp"
    try:
        descriptor = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
            json.dump(token, handle)
            handle.write("\n")
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(temporary, 0o600)
        os.replace(temporary, path)
        return True
    except OSError as error:
        _warn(f"could not persist refreshed token: {error}")
        return False
    finally:
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_UN)
        finally:
            os.close(lock_fd)


def _refresh(token):
    section = _read_client()
    client_id = section.get("client_id")
    client_secret = section.get("client_secret")
    token_uri = section.get("token_uri") or DEFAULT_TOKEN_URI
    if not client_id or not client_secret:
        raise AuthError("invalid_client", "client secret lacks client_id/client_secret")

    payload = urllib.parse.urlencode({
        "client_id": client_id,
        "client_secret": client_secret,
        "refresh_token": token["refresh_token"],
        "grant_type": "refresh_token",
    }).encode()
    request = urllib.request.Request(
        token_uri, data=payload, method="POST",
        headers={"Content-Type": "application/x-www-form-urlencoded",
                 "Accept": "application/json"})
    try:
        status, _headers, body = token_transport(request, TOKEN_TIMEOUT_SECONDS)
    except (urllib.error.URLError, TimeoutError, ConnectionError, OSError) as error:
        raise AuthError("transport", f"token refresh transport error: {error}") from error

    if int(status) != 200:
        code, message = _token_error(body)
        raise AuthError(code, message)

    try:
        data = json.loads(body) if body else None
    except (ValueError, TypeError) as error:
        raise AuthError("invalid_token_response",
                        f"token endpoint returned malformed JSON: {error}") from error
    if not isinstance(data, dict) or not isinstance(data.get("access_token"), str):
        raise AuthError("invalid_token_response", "token endpoint returned no access_token")

    try:
        expires_in = int(data.get("expires_in", 3600))
    except (TypeError, ValueError):
        expires_in = 3600
    refreshed = {
        "refresh_token": data.get("refresh_token") or token["refresh_token"],
        "access_token": data["access_token"],
        "expires_at": time.time() + expires_in,
    }
    _persist(refreshed, _token_path())
    return refreshed["access_token"]


def load_oauth_token():
    """Load a token and refresh it once when near expiry; return the access token."""
    token = _read_token()
    access = token.get("access_token")
    expires_at = token.get("expires_at")
    usable = (isinstance(access, str) and access
              and isinstance(expires_at, (int, float))
              and expires_at - time.time() > REFRESH_MARGIN_SECONDS)
    if usable:
        return access
    return _refresh(token)


def _default_mode():
    """OAuth when a token is configured, else the key-only ``auto`` mode."""
    try:
        token_present = os.path.isfile(_token_path())
    except OSError:
        token_present = False
    return "oauth" if token_present else "auto"


def resolve(*, mode=None, purpose="verify", strict=False):
    """Resolve a credential dict (``key``/``bearer``) or None.

    Precedence: explicit ``mode`` > ``VIDEO_SEARCH_DATAAPI_AUTH`` > the
    configured default. The default is ``oauth`` when an OAuth token file is
    present (e.g. the save-youtube-playlist credential) and ``auto`` otherwise,
    so a configured token is used without requiring an environment variable.
    """
    if mode is None:
        mode = os.environ.get("VIDEO_SEARCH_DATAAPI_AUTH")
    if mode is None:
        mode = _default_mode()
    mode = str(mode).strip().lower()

    if mode == "off":
        return None
    try:
        if mode == "auto":
            key = load_api_key()
            return {"kind": "key", "value": key} if key else None
        if mode == "key":
            key = load_api_key()
            if key:
                return {"kind": "key", "value": key}
            message = "VIDEO_SEARCH_DATAAPI_KEY is required for VIDEO_SEARCH_DATAAPI_AUTH=key"
            if strict and purpose != "discovery":
                raise AuthError("missing_key", message)
            _warn(f"{message}; falling back to yt-dlp")
            return None
        if mode == "oauth":
            return {"kind": "bearer", "value": load_oauth_token()}
        raise AuthError("config", f"unknown VIDEO_SEARCH_DATAAPI_AUTH={mode!r}")
    except AuthError as error:
        if purpose == "discovery":
            _warn(f"dataapi credential unavailable: {error}")
            return None
        if strict:
            raise
        _warn(f"dataapi credential unavailable: {error}; falling back to yt-dlp")
        return None
