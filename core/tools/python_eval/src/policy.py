import builtins as _p_builtins
from collections.abc import MutableMapping as _p_MutableMapping
import fnmatch as _p_fnmatch
import os as _p_os
import sys as _p_sys
import time as _p_time
import types as _p_types

_p_ORIGINAL_IMPORT = _p_builtins.__import__
_p_ENV_MARKERS = (
    "KEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "CREDENTIAL",
    "AUTH",
    "COOKIE",
    "PRIVATE",
)
_p_ENV_DROP_KEYS = ("HOME", "CREDENTIALS_DIRECTORY")
_p_REMOVED_BUILTINS = (
    "open",
    "exec",
    "eval",
    "compile",
    "input",
    "breakpoint",
    "help",
    "exit",
    "quit",
)

_p_ALLOWED_MODULES = frozenset(
    {
        "math",
        "cmath",
        "statistics",
        "decimal",
        "fractions",
        "random",
        "itertools",
        "functools",
        "operator",
        "collections",
        "collections.abc",
        "heapq",
        "bisect",
        "array",
        "copy",
        "copyreg",
        "json",
        "re",
        "string",
        "stringprep",
        "textwrap",
        "difflib",
        "unicodedata",
        "base64",
        "binascii",
        "hashlib",
        "hmac",
        "struct",
        "codecs",
        "csv",
        "datetime",
        "calendar",
        "enum",
        "dataclasses",
        "typing",
        "abc",
        "numbers",
        "pprint",
        "traceback",
        "warnings",
        "contextlib",
        "contextvars",
        "types",
        "weakref",
        "keyword",
        "ast",
        "token",
        "opcode",
        "dis",
        "graphlib",
        "reprlib",
        "quopri",
        "ipaddress",
        "shlex",
        "configparser",
        "html",
        "html.parser",
        "html.entities",
        "xml.etree.ElementTree",
        "argparse",
        "__future__",
        "colorsys",
        "annotationlib",
        "tomllib",
        "getopt",
        "optparse",
        "symtable",
        "this",
        "__hello__",
        "importlib.util",
        "secrets",
        "uuid",
        "logging",
        "unittest",
        "doctest",
        "io",
        "time",
        "fnmatch",
        "os",
        "posixpath",
        "ntpath",
        "genericpath",
        "pathlib",
        "shutil",
        "tempfile",
        "glob",
        "fileinput",
        "linecache",
        "tokenize",
        "mmap",
        "filecmp",
        "sysconfig",
        "platform",
        "locale",
        "gettext",
        "mimetypes",
        "stat",
        "inspect",
        "zoneinfo",
        "socket",
        "ssl",
        "http",
        "http.client",
        "http.cookies",
        "http.cookiejar",
        "urllib",
        "urllib.error",
        "urllib.parse",
        "urllib.request",
        "urllib.response",
        "urllib.robotparser",
        "ftplib",
        "imaplib",
        "smtplib",
        "poplib",
        "email",
        "xmlrpc.client",
        "dbm",
        "sqlite3",
        "zipfile",
        "tarfile",
        "gzip",
        "bz2",
        "lzma",
        "zipapp",
        "wave",
        "plistlib",
        "mailbox",
        "subprocess",
        "sys",
    }
)

_p_ALLOWED_PACKAGE_PREFIXES = frozenset(
    {
        "collections",
        "html",
        "http",
        "urllib",
        "email",
        "xmlrpc",
        "dbm",
        "sqlite3",
        "logging",
        "unittest",
        "pathlib",
        "sysconfig",
        "zoneinfo",
        "tomllib",
        "re",
        "json",
    }
)

_p_DENIED_MODULES = frozenset(
    {
        "threading",
        "_threading_local",
        "multiprocessing",
        "concurrent",
        "asyncio",
        "selectors",
        "socketserver",
        "queue",
        "sched",
        "signal",
        "resource",
        "pty",
        "tty",
        "curses",
        "termios",
        "fcntl",
        "timeit",
        "trace",
        "tracemalloc",
        "cProfile",
        "profile",
        "pstats",
        "codeop",
        "code",
        "bdb",
        "pdb",
        "cmd",
        "_pyrepl",
        "turtle",
        "antigravity",
        "getpass",
        "__phello__",
        "zipimport",
        "pkgutil",
        "modulefinder",
        "runpy",
        "site",
        "venv",
        "ensurepip",
        "pydoc",
        "rlcompleter",
        "py_compile",
        "compileall",
        "tabnanny",
        "pickle",
        "shelve",
        "pickletools",
        "marshal",
        "ctypes",
        "netrc",
        "webbrowser",
        "wsgiref",
        "xmlrpc.server",
        "http.server",
        "posix",
        "_io",
        "_pickle",
        "_thread",
        "_ctypes",
        "_multiprocessing",
    }
)

_p_GLOBALLY_DENIED_MODULES = frozenset(
    {
        "pickle",
        "shelve",
        "pickletools",
        "marshal",
        "multiprocessing",
        "ctypes",
        "zipimport",
        "_pickle",
        "_ctypes",
        "_multiprocessing",
    }
)

_p_BUILTIN_DECISIONS = {
    "_abc": "deny",
    "_ast": "deny",
    "_asyncio": "deny",
    "_bisect": "deny",
    "_blake2": "deny",
    "_bz2": "deny",
    "_codecs": "deny",
    "_codecs_cn": "deny",
    "_codecs_hk": "deny",
    "_codecs_iso2022": "deny",
    "_codecs_jp": "deny",
    "_codecs_kr": "deny",
    "_codecs_tw": "deny",
    "_collections": "deny",
    "_contextvars": "deny",
    "_csv": "deny",
    "_ctypes": "deny",
    "_ctypes_test": "deny",
    "_curses": "deny",
    "_curses_panel": "deny",
    "_datetime": "deny",
    "_dbm": "deny",
    "_decimal": "deny",
    "_elementtree": "deny",
    "_functools": "deny",
    "_hashlib": "deny",
    "_heapq": "deny",
    "_hmac": "deny",
    "_imp": "deny",
    "_interpchannels": "deny",
    "_interpqueues": "deny",
    "_interpreters": "deny",
    "_io": "deny",
    "_json": "deny",
    "_locale": "deny",
    "_lsprof": "deny",
    "_lzma": "deny",
    "_math_integer": "deny",
    "_md5": "deny",
    "_multibytecodec": "deny",
    "_multiprocessing": "deny",
    "_opcode": "deny",
    "_operator": "deny",
    "_pickle": "deny",
    "_posixshmem": "deny",
    "_posixsubprocess": "allow",
    "_queue": "deny",
    "_random": "deny",
    "_remote_debugging": "deny",
    "_sha1": "deny",
    "_sha2": "deny",
    "_sha3": "deny",
    "_signal": "deny",
    "_socket": "deny",
    "_sqlite3": "deny",
    "_sre": "deny",
    "_ssl": "deny",
    "_stat": "deny",
    "_statistics": "deny",
    "_string": "deny",
    "_struct": "deny",
    "_suggestions": "deny",
    "_symtable": "deny",
    "_sysconfig": "deny",
    "_testbuffer": "deny",
    "_testimportmultiple": "deny",
    "_testinternalcapi": "deny",
    "_testmultiphase": "deny",
    "_testsinglephase": "deny",
    "_thread": "deny",
    "_tkinter": "deny",
    "_tokenize": "deny",
    "_tracemalloc": "deny",
    "_types": "deny",
    "_typing": "deny",
    "_uuid": "deny",
    "_warnings": "deny",
    "_weakref": "deny",
    "_xxtestfuzz": "deny",
    "_zoneinfo": "deny",
    "_zstd": "deny",
    "array": "allow",
    "atexit": "deny",
    "binascii": "allow",
    "builtins": "deny",
    "cmath": "allow",
    "errno": "deny",
    "faulthandler": "deny",
    "fcntl": "deny",
    "gc": "deny",
    "grp": "deny",
    "itertools": "allow",
    "marshal": "deny",
    "math": "allow",
    "mmap": "allow",
    "posix": "deny",
    "pwd": "deny",
    "pyexpat": "deny",
    "readline": "deny",
    "resource": "deny",
    "select": "deny",
    "sys": "allow",
    "syslog": "deny",
    "termios": "deny",
    "time": "allow",
    "unicodedata": "allow",
    "xxsubtype": "deny",
    "zlib": "deny",
}

_p_FACADE_NAMES = ("os", "sys", "io", "importlib")
_p_PUBLIC_BUILTIN_ALLOW = frozenset(
    name for name, decision in _p_BUILTIN_DECISIONS.items() if decision == "allow"
)
_p_SYS_DECORATOR = None
_p_IO_DECORATOR = None
_p_ENV_SNAPSHOT = None
_p_INSTALLED = False
_p_MONITOR_TOOL = 4
_p_LINE_EVENT = None
_p_TIMEOUT_STATE = {"armed": False, "deadline": 0.0, "fired": False}
_p_CANCEL_CHECK = None
_p_CANCEL_STATE = {"fired": False}


class CancelledError(BaseException):
    pass


def _p_matches_any(name, patterns):
    for pattern in patterns:
        if _p_fnmatch.fnmatchcase(name, pattern):
            return True
    return False


class _p_ModuleDecorator:
    def __init__(self, keep=("*",), drop=(), replace=None, wrap=None):
        self._keep = tuple(keep)
        self._drop = tuple(drop)
        self._replace = dict(replace or {})
        self._wrap = dict(wrap or {})

    def apply(self, module):
        view = _p_types.ModuleType(module.__name__)
        for name in dir(module):
            if name.startswith("_"):
                continue
            if not _p_matches_any(name, self._keep):
                continue
            if _p_matches_any(name, self._drop):
                continue
            if name in self._replace or name in self._wrap:
                continue
            try:
                value = getattr(module, name)
            except BaseException:
                continue
            setattr(view, name, value)
        for name, value in self._replace.items():
            setattr(view, name, value)
        for name, factory in self._wrap.items():
            original = getattr(module, name, None)
            setattr(view, name, factory(original))
        return view


class _p_ImportlibFacade(_p_types.ModuleType):
    def __getattr__(self, name):
        if name.startswith("_"):
            raise AttributeError(name)
        raise ImportError(
            f"import of module 'importlib.{name}' is blocked by python_eval policy"
        )


class _p_EnvironView(_p_MutableMapping):
    __slots__ = ("_data",)

    def __init__(self, data):
        self._data = data

    def __getitem__(self, key):
        return self._data[key]

    def __setitem__(self, key, value):
        self._data[key] = value

    def __delitem__(self, key):
        del self._data[key]

    def __iter__(self):
        return iter(self._data)

    def __len__(self):
        return len(self._data)

    def copy(self):
        return dict(self._data)

    def __repr__(self):
        return f"environ({self._data!r})"


def _p_key_is_sensitive(key):
    upper = key.upper()
    if upper in _p_ENV_DROP_KEYS:
        return True
    for marker in _p_ENV_MARKERS:
        if marker in upper:
            return True
    return False


def _p_sanitized_environ():
    snapshot = {}
    for key, value in _p_os.environ.items():
        if _p_key_is_sensitive(key):
            continue
        snapshot[key] = value
    return snapshot


def _p_make_env_functions(environ):
    def getenv(key, default=None):
        if not isinstance(key, str):
            raise TypeError(
                f"str expected, not {type(key).__name__}"
            )
        return environ.get(key, default)

    def putenv(key, value):
        if not isinstance(key, str) or not isinstance(value, str):
            raise TypeError("str expected")
        environ[key] = value

    def unsetenv(key):
        if not isinstance(key, str):
            raise TypeError(
                f"str expected, not {type(key).__name__}"
            )
        environ.pop(key, None)

    return getenv, putenv, unsetenv


def _p_build_os_decorator(environ):
    getenv, putenv, unsetenv = _p_make_env_functions(environ)
    return _p_ModuleDecorator(
        keep=("*", "system", "popen", "exec*", "spawn*", "fork*", "kill*"),
        drop=(
            "_exit",
            "abort",
            "sys",
            "environb",
            "getenvb",
            "reload_environ",
        ),
        replace={"environ": environ},
        wrap={
            "getenv": lambda _original: getenv,
            "putenv": lambda _original: putenv,
            "unsetenv": lambda _original: unsetenv,
        },
    )


def _p_is_denied_module(name):
    root = name.split(".", 1)[0]
    if name in _p_DENIED_MODULES or root in _p_DENIED_MODULES:
        return True
    for denied in _p_DENIED_MODULES:
        if "." in denied and (name == denied or name.startswith(denied + ".")):
            return True
    if name == "xml.etree":
        return False
    if name == "xml.etree.ElementTree":
        return False
    if name == "xml" or name.startswith("xml."):
        return True
    return False


def _p_is_globally_denied(name):
    root = name.split(".", 1)[0]
    return name in _p_GLOBALLY_DENIED_MODULES or root in _p_GLOBALLY_DENIED_MODULES


def _p_blocked_message(name, global_policy=False):
    if global_policy or _p_is_globally_denied(name):
        return (
            f"import of module '{name}' is blocked by python_eval global policy"
        )
    return f"import of module '{name}' is blocked by python_eval policy"


def _p_request_allowed(name, fromlist):
    if not isinstance(name, str):
        return False
    if name in _p_FACADE_NAMES:
        return True
    if _p_is_denied_module(name):
        return False
    if name in _p_BUILTIN_DECISIONS:
        return _p_BUILTIN_DECISIONS[name] == "allow"
    if name in _p_ALLOWED_MODULES:
        return True
    if name == "os.path":
        return True
    items = tuple(fromlist) if fromlist else ()
    if name == "xml.etree" and "ElementTree" in items:
        return True
    root = name.split(".", 1)[0]
    if root in _p_ALLOWED_PACKAGE_PREFIXES:
        return True
    return False


def _p_is_env_path(path):
    if isinstance(path, bytes):
        try:
            path = _p_os.fsdecode(path)
        except BaseException:
            return False
    if not isinstance(path, str):
        return False
    basename = _p_os.path.basename(path)
    patterns = ("*.env", "*.env.*")
    for pattern in patterns:
        if _p_fnmatch.fnmatchcase(basename, pattern):
            return True
        if _p_fnmatch.fnmatchcase(path, pattern):
            return True
    return False


def _p_is_denied_read_path(path):
    if _p_is_env_path(path):
        return True
    if isinstance(path, bytes):
        try:
            path = _p_os.fsdecode(path)
        except BaseException:
            return False
    if not isinstance(path, str):
        return False
    try:
        canonical = _p_os.path.realpath(path)
    except BaseException:
        canonical = path
    return _p_is_env_path(canonical)


def _p_open_is_read(mode, flags):
    if isinstance(mode, str):
        if "+" in mode:
            return True
        if any(ch in mode for ch in "wax"):
            return False
        return True
    if isinstance(flags, int):
        return (flags & 3) != 1
    return True


_p_AUDIT_DEPTH = [0]


def _p_audit(event, args):
    if _p_AUDIT_DEPTH[0]:
        return
    _p_AUDIT_DEPTH[0] += 1
    try:
        if event == "open":
            path = args[0] if len(args) > 0 else None
            mode = args[1] if len(args) > 1 else None
            flags = args[2] if len(args) > 2 else None
            if _p_open_is_read(mode, flags) and _p_is_denied_read_path(path):
                raise PermissionError(
                    f"read access to env file '{path}' is blocked by python_eval policy"
                )
        elif event == "_thread.start_new_thread" or event == "_thread.start_joinable_thread":
            raise PermissionError(
                "thread creation is blocked by python_eval policy"
            )
        elif event == "sys.settrace":
            raise PermissionError(
                "sys.settrace is blocked by python_eval policy"
            )
        elif event == "sys.monitoring.register_callback":
            raise PermissionError(
                "sys.monitoring is blocked by python_eval policy"
            )
        elif event == "import":
            module = args[0] if args else None
            if isinstance(module, str) and _p_is_globally_denied(module):
                raise ImportError(_p_blocked_message(module, True))
    finally:
        _p_AUDIT_DEPTH[0] -= 1


class _p_ImportGuard:
    def find_spec(self, fullname, path=None, target=None):
        if _p_is_globally_denied(fullname):
            raise ImportError(_p_blocked_message(fullname, True))
        return None


class _p_PolicySession:
    def __init__(self):
        self._environ = _p_EnvironView(dict(_p_ENV_SNAPSHOT))
        self._facades = {}
        restricted = dict(_p_builtins.__dict__)
        for name in _p_REMOVED_BUILTINS:
            restricted.pop(name, None)
        restricted["__import__"] = self._import
        self.builtins = restricted

    def _facade(self, name, module):
        cached = self._facades.get(name)
        if cached is not None:
            return cached
        if name == "os":
            decorator = _p_build_os_decorator(self._environ)
            view = decorator.apply(module)
        elif name == "sys":
            view = _p_SYS_DECORATOR.apply(module)
        elif name == "io":
            view = _p_IO_DECORATOR.apply(module)
        else:
            view = self._build_importlib_facade(module)
        self._facades[name] = view
        return view

    def _build_importlib_facade(self, module):
        session = self
        view = _p_ImportlibFacade(module.__name__)

        def import_module(name, package=None):
            if not isinstance(name, str):
                raise TypeError(
                    f"import_module() argument 'name' must be str, not {type(name).__name__}"
                )
            if name.startswith("."):
                raise ImportError(
                    "relative imports are blocked by python_eval policy"
                )
            if not _p_request_allowed(name, ()):
                raise ImportError(_p_blocked_message(name))
            loaded = module.import_module(name, package)
            return session._view_for(loaded)

        view.import_module = import_module
        view.util = module.import_module("importlib.util")
        return view

    def _view_for(self, module):
        name = getattr(module, "__name__", None)
        if isinstance(name, str) and name in _p_FACADE_NAMES:
            return self._facade(name, module)
        return module

    def _import(self, name, globals=None, locals=None, fromlist=(), level=0):
        if level != 0:
            raise ImportError(
                "relative imports are blocked by python_eval policy"
            )
        if not _p_request_allowed(name, fromlist):
            raise ImportError(_p_blocked_message(name))
        module = _p_ORIGINAL_IMPORT(name, globals, locals, fromlist, level)
        return self._view_for(module)


def _p_global_import(name, globals=None, locals=None, fromlist=(), level=0):
    if isinstance(name, str) and _p_is_globally_denied(name):
        raise ImportError(_p_blocked_message(name, True))
    return _p_ORIGINAL_IMPORT(name, globals, locals, fromlist, level)


def _p_on_line(code, line):
    state = _p_TIMEOUT_STATE
    if not state["armed"]:
        return None
    filename = code.co_filename
    if filename in ("<python_eval_harness>", "<python_eval_policy>"):
        return None
    if _p_CANCEL_CHECK is not None and _p_CANCEL_CHECK():
        _p_CANCEL_STATE["fired"] = True
        raise CancelledError("python_eval cancelled")
    if _p_time.monotonic() >= state["deadline"]:
        state["fired"] = True
        raise TimeoutError("python_eval timed out")
    return None


def _policy_start_timeout(deadline):
    state = _p_TIMEOUT_STATE
    state["deadline"] = deadline
    state["fired"] = False
    state["armed"] = True
    _p_CANCEL_STATE["fired"] = False
    _p_sys.monitoring.set_events(_p_MONITOR_TOOL, _p_LINE_EVENT)


def _policy_stop_timeout():
    state = _p_TIMEOUT_STATE
    state["armed"] = False
    _p_sys.monitoring.set_events(_p_MONITOR_TOOL, 0)


def _policy_timeout_fired():
    return _p_TIMEOUT_STATE["fired"]


def _policy_cancelled():
    return _p_CANCEL_STATE["fired"]


def _policy_install_hooks():
    global _p_ENV_SNAPSHOT
    global _p_INSTALLED
    global _p_SYS_DECORATOR
    global _p_IO_DECORATOR
    global _p_LINE_EVENT
    global _p_CANCEL_CHECK
    if _p_INSTALLED:
        return
    _p_CANCEL_CHECK = _python_eval_cancel_requested
    if set(_p_BUILTIN_DECISIONS) != set(_p_sys.builtin_module_names):
        raise RuntimeError(
            "python_eval builtin module classification is incomplete"
        )
    _p_ENV_SNAPSHOT = _p_sanitized_environ()
    _p_SYS_DECORATOR = _p_ModuleDecorator(
        keep=("version", "version_info", "platform", "maxsize")
    )
    _p_IO_DECORATOR = _p_ModuleDecorator(
        keep=(
            "StringIO",
            "BytesIO",
            "UnsupportedOperation",
            "DEFAULT_BUFFER_SIZE",
            "SEEK_SET",
            "SEEK_CUR",
            "SEEK_END",
        )
    )
    _p_LINE_EVENT = _p_sys.monitoring.events.LINE
    _p_sys.monitoring.use_tool_id(_p_MONITOR_TOOL, "python_eval")
    _p_sys.monitoring.register_callback(
        _p_MONITOR_TOOL, _p_LINE_EVENT, _p_on_line
    )
    _p_sys.addaudithook(_p_audit)
    _p_sys.meta_path.insert(0, _p_ImportGuard())
    _p_builtins.__import__ = _p_global_import
    _p_INSTALLED = True


def _policy_new_session():
    return _p_PolicySession()
