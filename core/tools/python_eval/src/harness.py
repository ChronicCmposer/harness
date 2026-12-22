import ast as _ast
import builtins as _builtins
import io as _io
import sys as _sys
import time as _time
import traceback as _traceback

_HARNESS_FILENAME = "<python_eval_harness>"
_POLICY_FILENAME = "<python_eval_policy>"
_USER_FILENAME = "<python_eval>"
_OPEN_UNAVAILABLE_MESSAGE = (
    "name 'open' is not defined: python_eval disables the built-in open function; "
    "use os.open() with os.read() and os.write() for file descriptors, or "
    "pathlib.Path.read_text() and pathlib.Path.write_text() for text files"
)

def _build_runner():
    install_hooks = _policy_install_hooks
    new_session = _policy_new_session
    start_timeout = _policy_start_timeout
    stop_timeout = _policy_stop_timeout
    timeout_fired = _policy_timeout_fired
    cancelled_fired = _policy_cancelled
    install_hooks()
    parse = _ast.parse
    Expr = _ast.Expr
    Module = _ast.Module
    Expression = _ast.Expression
    compile_fn = compile
    exec_fn = exec
    eval_fn = eval
    repr_fn = repr
    str_fn = str
    type_fn = type
    isinstance_fn = isinstance
    StringIO = _io.StringIO
    monotonic = _time.monotonic
    extract_tb = _traceback.extract_tb
    format_list = _traceback.format_list
    format_exception_only = _traceback.format_exception_only

    def safe_str(value):
        try:
            return str_fn(value)
        except BaseException:
            return ""

    def exception_name(exc):
        try:
            return type_fn(exc).__name__
        except BaseException:
            return "Exception"

    def add_open_hint(exc):
        try:
            if isinstance_fn(exc, _builtins.NameError) and exc.name == "open":
                exc.args = (_OPEN_UNAVAILABLE_MESSAGE,)
        except BaseException:
            pass

    def format_exception(exc):
        try:
            tb = exc.__traceback__
            frames = []
            if tb is not None:
                started = False
                for frame in extract_tb(tb):
                    if frame.filename == _HARNESS_FILENAME:
                        continue
                    if frame.filename == _POLICY_FILENAME:
                        continue
                    if not started:
                        if frame.filename != _USER_FILENAME:
                            continue
                        started = True
                    frames.append(frame)
            parts = format_list(frames)
            parts.extend(format_exception_only(type_fn(exc), exc))
            return "".join(parts).rstrip()
        except BaseException:
            return ""

    def run(code, timeout_seconds):
        stdout_buf = StringIO()
        stderr_buf = StringIO()
        saved_stdout = _sys.stdout
        saved_stderr = _sys.stderr
        result_present = False
        result_text = ""
        exc_type = ""
        exc_message = ""
        exc_traceback = ""
        timed_out = False
        cancelled = False
        deadline = monotonic() + timeout_seconds
        session = new_session()
        env = {
            "__name__": "__main__",
            "__builtins__": session.builtins,
        }
        _sys.stdout = stdout_buf
        _sys.stderr = stderr_buf
        try:
            try:
                tree = parse(code, _USER_FILENAME, "exec")
                body = list(tree.body)
                trailing = None
                if body and isinstance_fn(body[-1], Expr):
                    trailing = body.pop()
                prefix_module = Module(body=body, type_ignores=[])
                prefix_code = compile_fn(prefix_module, _USER_FILENAME, "exec")
                expr_code = None
                if trailing is not None:
                    expr_code = compile_fn(
                        Expression(body=trailing.value),
                        _USER_FILENAME,
                        "eval",
                    )
            except BaseException as exc:
                add_open_hint(exc)
                exc_type = exception_name(exc)
                exc_message = safe_str(exc)
                exc_traceback = format_exception(exc)
            else:
                start_timeout(deadline)
                try:
                    exec_fn(prefix_code, env, env)
                    if expr_code is not None:
                        value = eval_fn(expr_code, env, env)
                        rendered = repr_fn(value)
                        result_present = True
                        result_text = rendered
                except BaseException as exc:
                    add_open_hint(exc)
                    was_cancelled = cancelled_fired()
                    was_timeout = timeout_fired()
                    stop_timeout()
                    exc_type = exception_name(exc)
                    exc_message = safe_str(exc)
                    exc_traceback = format_exception(exc)
                    timed_out = was_timeout
                    cancelled = was_cancelled
                finally:
                    stop_timeout()
                if cancelled_fired():
                    cancelled = True
                    timed_out = False
                    if exc_type != "CancelledError":
                        exc_type = "CancelledError"
                        exc_message = "python_eval cancelled"
                        exc_traceback = ""
                    result_present = False
                    result_text = ""
                elif timeout_fired():
                    timed_out = True
                    if exc_type == "":
                        exc_type = "TimeoutError"
                        exc_message = "python_eval timed out"
                elif not timed_out and monotonic() >= deadline:
                    timed_out = True
                    exc_type = "TimeoutError"
                    exc_message = "python_eval timed out"
        finally:
            _sys.stdout = saved_stdout
            _sys.stderr = saved_stderr
            stop_timeout()
        try:
            stdout_text = stdout_buf.getvalue()
        except BaseException:
            stdout_text = ""
        try:
            stderr_text = stderr_buf.getvalue()
        except BaseException:
            stderr_text = ""
        return (
            result_present,
            result_text,
            stdout_text,
            stderr_text,
            exc_type,
            exc_message,
            exc_traceback,
            timed_out,
            cancelled,
        )

    return run

run = _build_runner()
