use std::env;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use python_eval::{PythonEval, PythonEvalConfig, SUPPORTED_VERSION};
use serde_json::Value;

fn version_tuple_repr() -> String {
    format!(
        "({})",
        SUPPORTED_VERSION
            .split('.')
            .collect::<Vec<_>>()
            .join(", ")
    )
}

const ALLOWED_MODULES: &[&str] = &[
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
    "secrets",
    "uuid",
    "importlib",
    "importlib.util",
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
];

const DENIED_MODULES: &[&str] = &[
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
    "xml",
    "xml.etree",
    "xml.dom",
    "xml.sax",
    "xml.parsers.expat",
];

const BUILTIN_ALLOWED: &[&str] = &[
    "math",
    "cmath",
    "itertools",
    "time",
    "unicodedata",
    "array",
    "binascii",
    "mmap",
    "sys",
    "_posixsubprocess",
];

const SENSITIVE_KEYS: &[&str] = &[
    "HARNESS_SECRET_TOKEN",
    "HARNESS_PASSWORD",
    "MY_AUTH_VALUE",
    "COOKIE_JAR",
    "PRIVATE_ID",
    "SSH_KEY",
    "CREDENTIAL_STORE",
    "PASSWD_X",
];

fn parse_result(content: &str) -> Value {
    serde_json::from_str(content)
        .unwrap_or_else(|error| panic!("result content must be JSON: {error}: {content}"))
}

fn expect_ok(eval: &PythonEval, code: &str) -> Value {
    let result = eval.execute(SUPPORTED_VERSION, code);
    assert!(!result.is_error, "expected ok result: {}", result.content);
    parse_result(&result.content)
}

fn expect_error(eval: &PythonEval, code: &str) -> Value {
    let result = eval.execute(SUPPORTED_VERSION, code);
    assert!(result.is_error, "expected error result: {}", result.content);
    assert!(
        result.content.starts_with('{'),
        "expected JSON envelope: {}",
        result.content
    );
    parse_result(&result.content)
}

fn result_repr(eval: &PythonEval, code: &str) -> String {
    let value = expect_ok(eval, code);
    assert_eq!(value["ok"], true, "{value}");
    value["result"]
        .as_str()
        .expect("result must be a string")
        .to_owned()
}

fn setup_workdir() -> PathBuf {
    let base = env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let work = base.join(format!("python_eval_restrictions_{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).expect("create restriction test directory");
    work
}

fn path_literal(path: &Path) -> String {
    serde_json::to_string(&path.to_string_lossy()).expect("encode path")
}

#[test]
fn restriction_policy() {
    let work = setup_workdir();
    let plain = work.join("plain.txt");
    let secret_env = work.join("secret.env");
    let dot_env = work.join(".env");
    let env_local = work.join("app.env.local");
    let readonly_env = work.join("readonly.env");
    let symlink_env = work.join("link.txt");
    let nested_dir = work.join("nested.env.dir");
    let nested_file = nested_dir.join("inside.txt");
    let write_env = work.join("update.env");
    let os_write_env = work.join("oswrite.env");
    let new_env = work.join("created.env.local");

    fs::write(&plain, "plain-ok").expect("write plain file");
    fs::write(&secret_env, "SECRET=1").expect("write secret env");
    fs::write(&dot_env, "DOT=1").expect("write dot env");
    fs::write(&env_local, "LOCAL=1").expect("write env local");
    fs::write(&readonly_env, "READ=1").expect("write readonly env");
    fs::write(&write_env, "old-content").expect("write update env");
    fs::create_dir_all(&nested_dir).expect("create nested dir");
    fs::write(&nested_file, "nested").expect("write nested file");
    symlink(&secret_env, &symlink_env).expect("create symlink to env");

    for key in SENSITIVE_KEYS {
        unsafe { env::set_var(key, "sensitive-value") };
    }
    unsafe { env::set_var("HARNESS_VISIBLE_FLAG", "visible-value") };

    let eval = PythonEval::new(PythonEvalConfig::default()).expect("initialize python_eval");

    let facades = result_repr(
        &eval,
        concat!(
            "import sys\n",
            "(\n",
            "    sys.version_info[:3],\n",
            "    sys.platform,\n",
            "    type(sys.maxsize).__name__,\n",
            "    isinstance(sys.version, str),\n",
            "    isinstance(sys.path, list),\n",
            "    isinstance(sys.modules, dict),\n",
            "    hasattr(sys, 'settrace'),\n",
            "    hasattr(sys, 'stdin'),\n",
            "    hasattr(sys, 'stdout'),\n",
            "    hasattr(sys, 'stderr'),\n",
            "    sys.stdout is not None,\n",
            ")\n",
        ),
    );
    assert_eq!(
        facades,
        format!(
            "({}, 'linux', 'int', True, True, True, True, True, True, True, True)",
            version_tuple_repr()
        )
    );

    let io_probe = result_repr(
        &eval,
        concat!(
            "import io\n",
            "names = (\n",
            "    'open', 'open_code', 'FileIO', 'TextIOWrapper', 'TextIOBase',\n",
            "    'BufferedReader', 'BufferedWriter', 'BufferedRandom', 'BufferedRWPair',\n",
            "    'BufferedIOBase', 'RawIOBase', 'IOBase', 'IncrementalNewlineDecoder',\n",
            "    'StringIO', 'BytesIO',\n",
            ")\n",
            "(\n",
            "    [n for n in names if not hasattr(io, n)],\n",
            "    io.StringIO('x').read(),\n",
            "    io.BytesIO(b'y').read(),\n",
            ")\n",
        ),
    );
    assert_eq!(io_probe, "([], 'x', b'y')");

    let builtins_check = result_repr(
        &eval,
        concat!(
            "missing = [n for n in ('exit', 'quit') if n in __builtins__]\n",
            "restored = [n for n in ('open', 'exec', 'eval', 'compile', 'input', 'breakpoint', 'help') if n not in __builtins__]\n",
            "core = all(n in __builtins__ for n in ('getattr', 'setattr', 'hasattr', 'dir', 'vars', 'type', 'isinstance', 'print', 'range', 'len'))\n",
            "import_ok = __builtins__['__import__'] is __import__\n",
            "(missing, restored, core, import_ok)\n",
        ),
    );
    assert_eq!(builtins_check, "([], [], True, True)");

    let restored_builtins = result_repr(
        &eval,
        concat!(
            "namespace = {}\n",
            "exec('value = 4', namespace)\n",
            "compiled = compile('2 + 3', '<x>', 'eval')\n",
            "(eval('1 + 1'), namespace['value'], eval(compiled))\n",
        ),
    );
    assert_eq!(restored_builtins, "(2, 4, 5)");

    let open_probe_path = work.join("open_probe.txt");
    let open_probe = result_repr(
        &eval,
        &format!(
            concat!(
                "with open({path}, 'w') as handle:\n",
                "    handle.write('opened-content')\n",
                "with open({path}) as handle:\n",
                "    content = handle.read()\n",
                "content\n",
            ),
            path = path_literal(&open_probe_path),
        ),
    );
    assert_eq!(open_probe, "'opened-content'");

    let allowed_literal = serde_json::to_string(&ALLOWED_MODULES).expect("encode allowed modules");
    let imports = result_repr(
        &eval,
        &format!(
            concat!(
                "failures = []\n",
                "for name in {}:\n",
                "    try:\n",
                "        __import__(name)\n",
                "    except BaseException as exc:\n",
                "        failures.append((name, type(exc).__name__, str(exc)))\n",
                "failures\n",
            ),
            allowed_literal
        ),
    );
    assert_eq!(imports, "[]");

    let submodule_imports = result_repr(
        &eval,
        concat!(
            "import urllib.request\n",
            "import urllib.parse\n",
            "import email.message\n",
            "import http.client\n",
            "import collections.abc\n",
            "from xml.etree import ElementTree\n",
            "import logging\n",
            "logging.getLogger('x')\n",
            "import sqlite3.dbapi2\n",
            "import dbm.sqlite3\n",
            "True\n",
        ),
    );
    assert_eq!(submodule_imports, "True");

    let importlib_probe = result_repr(
        &eval,
        concat!(
            "import importlib\n",
            "issues = []\n",
            "if sorted(n for n in dir(importlib) if not n.startswith('_')) != ['import_module', 'util']:\n",
            "    issues.append(('surface', sorted(n for n in dir(importlib) if not n.startswith('_'))))\n",
            "json_module = importlib.import_module('json')\n",
            "if json_module.dumps({'a': 1}) != '{\"a\": 1}':\n",
            "    issues.append('json')\n",
            "os_module = importlib.import_module('os')\n",
            "if hasattr(os_module, 'getenvb') or not callable(getattr(os_module, 'system', None)):\n",
            "    issues.append('os-facade')\n",
            "util_module = importlib.import_module('importlib.util')\n",
            "if util_module is not importlib.util or not callable(util_module.spec_from_file_location):\n",
            "    issues.append('util-surface')\n",
            "if not isinstance(util_module.MAGIC_NUMBER, bytes):\n",
            "    issues.append('util-magic')\n",
            "for name in ('threading', 'asyncio', 'http.server', 'pickle', 'zipimport', 'importlib.machinery', 'importlib.abc'):\n",
            "    try:\n",
            "        importlib.import_module(name)\n",
            "        issues.append((name, 'allowed'))\n",
            "    except ImportError as exc:\n",
            "        text = str(exc)\n",
            "        expected_global = name in ('pickle', 'zipimport')\n",
            "        if name not in text or 'blocked by python_eval' not in text:\n",
            "            issues.append((name, 'message', text))\n",
            "        elif expected_global != ('global policy' in text):\n",
            "            issues.append((name, 'scope', text))\n",
            "    except BaseException as exc:\n",
            "        issues.append((name, type(exc).__name__, str(exc)))\n",
            "issues\n",
        ),
    );
    assert_eq!(importlib_probe, "[]");

    let importlib_util_probe = result_repr(
        &eval,
        concat!(
            "import importlib.util\n",
            "from importlib import util as util_alias\n",
            "from importlib.util import spec_from_file_location\n",
            "import importlib\n",
            "(\n",
            "    importlib.util is util_alias,\n",
            "    util_alias is importlib.import_module('importlib.util'),\n",
            "    spec_from_file_location is util_alias.spec_from_file_location,\n",
            ")\n",
        ),
    );
    assert_eq!(importlib_util_probe, "(True, True, True)");

    let importlib_submodule = expect_error(&eval, "import importlib.machinery\n");
    assert_eq!(importlib_submodule["exception"]["type"], "ImportError");
    let importlib_submodule_message = importlib_submodule["exception"]["message"]
        .as_str()
        .expect("message");
    assert!(
        importlib_submodule_message.contains("importlib.machinery"),
        "{importlib_submodule_message}"
    );
    assert!(
        importlib_submodule_message.contains("blocked by python_eval"),
        "{importlib_submodule_message}"
    );

    let os_path_probe = result_repr(
        &eval,
        concat!(
            "import os.path\n",
            "import os\n",
            "from os import path as ospath\n",
            "(os.path.join('a', 'b'), ospath.join('a', 'b'), os.path is ospath)\n",
        ),
    );
    assert_eq!(os_path_probe, "('a/b', 'a/b', True)");

    let xml_probe = result_repr(
        &eval,
        concat!(
            "import xml.etree.ElementTree as ET\n",
            "root = ET.fromstring('<a><b>1</b></a>')\n",
            "root.find('b').text\n",
        ),
    );
    assert_eq!(xml_probe, "'1'");

    let xml_from_probe = result_repr(
        &eval,
        concat!(
            "from xml.etree import ElementTree as ET\n",
            "ET.fromstring('<a><b>2</b></a>').find('b').text\n",
        ),
    );
    assert_eq!(xml_from_probe, "'2'");

    let denied_literal = serde_json::to_string(&DENIED_MODULES).expect("encode denied modules");
    let denied_imports = result_repr(
        &eval,
        &format!(
            concat!(
                "failures = []\n",
                "for name in {}:\n",
                "    try:\n",
                "        __import__(name)\n",
                "        failures.append((name, 'allowed'))\n",
                "    except ImportError as exc:\n",
                "        text = str(exc)\n",
                "        if name not in text or 'blocked by python_eval' not in text:\n",
                "            failures.append((name, 'message', text))\n",
                "    except BaseException as exc:\n",
                "        failures.append((name, type(exc).__name__, str(exc)))\n",
                "failures\n",
            ),
            denied_literal
        ),
    );
    assert_eq!(denied_imports, "[]");

    let direct_denied = expect_error(&eval, "import threading\n");
    assert_eq!(direct_denied["exception"]["type"], "ImportError");
    assert!(
        direct_denied["exception"]["message"]
            .as_str()
            .expect("message")
            .contains("threading")
    );
    let direct_pickle = expect_error(&eval, "import pickle\n");
    assert_eq!(direct_pickle["exception"]["type"], "ImportError");
    assert!(
        direct_pickle["exception"]["message"]
            .as_str()
            .expect("message")
            .contains("pickle")
    );

    let global_hook = expect_error(&eval, "import logging.handlers\n");
    assert_eq!(global_hook["exception"]["type"], "ImportError");
    let global_message = global_hook["exception"]["message"]
        .as_str()
        .expect("message");
    assert!(global_message.contains("pickle"), "{global_message}");
    assert!(global_message.contains("global policy"), "{global_message}");

    let builtin_literal =
        serde_json::to_string(&BUILTIN_ALLOWED).expect("encode allowed builtin modules");
    let builtin_inventory = result_repr(
        &eval,
        &format!(
            concat!(
                "import logging\n",
                "allowed = set({})\n",
                "failures = []\n",
                "names = logging.sys.builtin_module_names\n",
                "for name in names:\n",
                "    try:\n",
                "        __import__(name)\n",
                "        if name not in allowed:\n",
                "            failures.append((name, 'unexpected-allow'))\n",
                "    except ImportError as exc:\n",
                "        if name in allowed:\n",
                "            failures.append((name, 'unexpected-deny'))\n",
                "        elif name not in str(exc):\n",
                "            failures.append((name, 'missing-name'))\n",
                "    except BaseException as exc:\n",
                "        failures.append((name, type(exc).__name__, str(exc)))\n",
                "(failures, len(names), sorted(allowed - set(names)))\n",
            ),
            builtin_literal
        ),
    );
    assert_eq!(builtin_inventory, "([], 108, [])");

    let env_probe = result_repr(
        &eval,
        concat!(
            "import os\n",
            "sensitive_missing = all(k not in os.environ for k in (",
            "'HARNESS_SECRET_TOKEN', 'HARNESS_PASSWORD', 'MY_AUTH_VALUE', ",
            "'COOKIE_JAR', 'PRIVATE_ID', 'SSH_KEY', 'CREDENTIAL_STORE', ",
            "'PASSWD_X', 'HOME'))\n",
            "visible_present = os.environ.get('HARNESS_VISIBLE_FLAG') == 'visible-value'\n",
            "getenv_secret = os.getenv('HARNESS_SECRET_TOKEN')\n",
            "getenv_visible = os.getenv('HARNESS_VISIBLE_FLAG') == 'visible-value'\n",
            "os.environ['HARNESS_ASSIGN_COPY'] = 'assigned'\n",
            "os.putenv('HARNESS_PUT_COPY', 'put')\n",
            "get_local = (os.getenv('HARNESS_ASSIGN_COPY'), os.environ.get('HARNESS_PUT_COPY'))\n",
            "os.unsetenv('HARNESS_PUT_COPY')\n",
            "after_unset = os.environ.get('HARNESS_PUT_COPY')\n",
            "hidden_env = hasattr(os, 'getenvb') or hasattr(os, 'environb')\n",
            "facade_missing = [n for n in ('system', 'popen', 'execl', 'execv', 'execve', 'spawnv', 'spawnl', 'fork', 'forkpty', 'kill', 'killpg') if not callable(getattr(os, n, None))]\n",
            "facade_dropped = [n for n in ('_exit', 'abort', 'sys', 'environb', 'getenvb') if hasattr(os, n)]\n",
            "(sensitive_missing, visible_present, getenv_secret, getenv_visible, get_local, after_unset, hidden_env, facade_missing, facade_dropped)\n",
        ),
    );
    assert_eq!(
        env_probe,
        "(True, True, None, True, ('assigned', 'put'), None, False, [], [])"
    );
    let env_fresh = result_repr(
        &eval,
        "import os\n'HARNESS_ASSIGN_COPY' in os.environ\n",
    );
    assert_eq!(env_fresh, "False");
    for key in SENSITIVE_KEYS {
        assert_eq!(
            env::var(key).ok().as_deref(),
            Some("sensitive-value"),
            "host env mutated for {key}"
        );
    }
    assert_eq!(
        env::var("HARNESS_VISIBLE_FLAG").ok().as_deref(),
        Some("visible-value")
    );
    assert!(env::var("HARNESS_ASSIGN_COPY").is_err());
    assert!(env::var("HARNESS_PUT_COPY").is_err());

    let thread_probe = result_repr(
        &eval,
        concat!(
            "import logging\n",
            "issues = []\n",
            "def target():\n",
            "    pass\n",
            "try:\n",
            "    t = logging.threading.Thread(target=target)\n",
            "    t.start()\n",
            "    issues.append('thread-started')\n",
            "except PermissionError:\n",
            "    pass\n",
            "except BaseException as exc:\n",
            "    issues.append(type(exc).__name__ + ':' + str(exc))\n",
            "try:\n",
            "    logging.threading._start_joinable_thread(target)\n",
            "    issues.append('joinable-thread-started')\n",
            "except PermissionError:\n",
            "    pass\n",
            "except BaseException as exc:\n",
            "    issues.append(type(exc).__name__ + ':' + str(exc))\n",
            "try:\n",
            "    logging.sys.modules['_thread'].start_new_thread(target, ())\n",
            "    issues.append('raw-thread-started')\n",
            "except PermissionError:\n",
            "    pass\n",
            "except BaseException as exc:\n",
            "    issues.append(type(exc).__name__ + ':' + str(exc))\n",
            "issues\n",
        ),
    );
    assert_eq!(thread_probe, "[]");

    let subprocess_probe = result_repr(
        &eval,
        concat!(
            "import os\n",
            "import subprocess\n",
            "completed = subprocess.run(['/bin/sh', '-c', 'printf child-ok'], capture_output=True, text=True)\n",
            "popen_output = os.popen('/bin/echo os-ok').read().strip()\n",
            "(completed.returncode, completed.stdout, completed.stderr, popen_output)\n",
        ),
    );
    assert_eq!(subprocess_probe, "(0, 'child-ok', '', 'os-ok')");

    let file_probe = result_repr(
        &eval,
        &format!(
            concat!(
                "from pathlib import Path\n",
                "import os\n",
                "plain = Path({plain})\n",
                "plain_read = plain.read_text()\n",
                "denied_paths = [{secret}, {dot}, {env_local}, {symlink}, {nested}, {readonly}]\n",
                "audit_failures = []\n",
                "for item in denied_paths:\n",
                "    try:\n",
                "        Path(item).read_text()\n",
                "        audit_failures.append((item, 'read-allowed'))\n",
                "    except PermissionError as exc:\n",
                "        if 'blocked by python_eval' not in str(exc):\n",
                "            audit_failures.append((item, 'message', str(exc)))\n",
                "    except BaseException as exc:\n",
                "        audit_failures.append((item, type(exc).__name__, str(exc)))\n",
                "try:\n",
                "    fd = os.open({secret}, os.O_RDONLY)\n",
                "    os.close(fd)\n",
                "    audit_failures.append('os-open-read-allowed')\n",
                "except PermissionError:\n",
                "    pass\n",
                "except BaseException as exc:\n",
                "    audit_failures.append(('os-open', type(exc).__name__, str(exc)))\n",
                "try:\n",
                "    fd = os.open({secret}, os.O_RDWR)\n",
                "    os.close(fd)\n",
                "    audit_failures.append('os-open-rdwr-allowed')\n",
                "except PermissionError:\n",
                "    pass\n",
                "Path({write_env}).write_text('new-content')\n",
                "fd = os.open({os_write_env}, os.O_WRONLY | os.O_CREAT, 0o600)\n",
                "os.write(fd, b'os-written')\n",
                "os.close(fd)\n",
                "Path({new_env}).write_text('created')\n",
                "(plain_read, audit_failures)\n",
            ),
            plain = path_literal(&plain),
            secret = path_literal(&secret_env),
            dot = path_literal(&dot_env),
            env_local = path_literal(&env_local),
            symlink = path_literal(&symlink_env),
            nested = path_literal(&nested_file),
            readonly = path_literal(&readonly_env),
            write_env = path_literal(&write_env),
            os_write_env = path_literal(&os_write_env),
            new_env = path_literal(&new_env),
        ),
    );
    assert_eq!(file_probe, "('plain-ok', [])");
    assert_eq!(
        fs::read_to_string(&write_env).expect("read updated env"),
        "new-content"
    );
    assert_eq!(
        fs::read_to_string(&os_write_env).expect("read os-written env"),
        "os-written"
    );
    assert_eq!(
        fs::read_to_string(&new_env).expect("read created env"),
        "created"
    );

    let open_env_probe = result_repr(
        &eval,
        &format!(
            concat!(
                "result = 'unexpected'\n",
                "try:\n",
                "    open({secret}).read()\n",
                "    result = 'read-allowed'\n",
                "except PermissionError as exc:\n",
                "    result = 'blocked' if 'blocked by python_eval' in str(exc) else str(exc)\n",
                "result\n",
            ),
            secret = path_literal(&secret_env),
        ),
    );
    assert_eq!(open_env_probe, "'blocked'");

    let network_probe = result_repr(
        &eval,
        concat!(
            "import socket\n",
            "import ssl\n",
            "context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)\n",
            "server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)\n",
            "server.bind(('127.0.0.1', 0))\n",
            "server.listen(1)\n",
            "port = server.getsockname()[1]\n",
            "client = socket.socket(socket.AF_INET, socket.SOCK_STREAM)\n",
            "client.connect(('127.0.0.1', port))\n",
            "conn, addr = server.accept()\n",
            "client.sendall(b'ping')\n",
            "received = conn.recv(4)\n",
            "conn.close()\n",
            "client.close()\n",
            "server.close()\n",
            "(received, hasattr(context, 'wrap_socket'))\n",
        ),
    );
    assert_eq!(network_probe, "(b'ping', True)");

    drop(eval);
    for key in SENSITIVE_KEYS {
        unsafe { env::remove_var(key) };
    }
    unsafe { env::remove_var("HARNESS_VISIBLE_FLAG") };
    let _ = fs::remove_dir_all(&work);
}
