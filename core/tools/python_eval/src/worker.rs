use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_long, c_void};
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::mem::MaybeUninit;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::ptr;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use framework::CancellationToken;

use crate::ffi;
use crate::{PythonEvalConfig, SUPPORTED_VERSION};

const POISON_GRACE: Duration = Duration::from_millis(250);
const WORKER_THREAD_NAME: &str = "python-eval";
const HARNESS_FILENAME: &[u8] = b"<python_eval_harness>\0";
const POLICY_FILENAME: &[u8] = b"<python_eval_policy>\0";
const STDLIB_ARCHIVE: &[u8] = include_bytes!(env!("PYTHON_EVAL_STDLIB_ARCHIVE"));
const HARNESS_SOURCE: &str = include_str!("harness.py");
const POLICY_SOURCE: &str = include_str!("policy.py");

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ExecutionOutcome {
    pub has_result: bool,
    pub result: String,
    pub stdout: String,
    pub stderr: String,
    pub exception_type: String,
    pub exception_message: String,
    pub exception_traceback: String,
    pub timed_out: bool,
    pub cancelled: bool,
}

enum Request {
    Execute {
        code: String,
        reply: SyncSender<Result<ExecutionOutcome, String>>,
        cancellation: CancellationToken,
    },
    Shutdown,
}

pub(crate) struct Worker {
    timeout: Duration,
    inner: Mutex<WorkerInner>,
}

struct WorkerInner {
    sender: Option<SyncSender<Request>>,
    handle: Option<JoinHandle<()>>,
    poisoned: bool,
}

impl Worker {
    pub(crate) fn new(config: &PythonEvalConfig) -> Result<Self, String> {
        let timeout = config.timeout;
        let (sender, receiver) = sync_channel::<Request>(1);
        let (ready_sender, ready_receiver) = sync_channel::<Result<(), String>>(1);
        let handle = thread::Builder::new()
            .name(WORKER_THREAD_NAME.to_owned())
            .spawn(move || worker_main(receiver, ready_sender, timeout))
            .map_err(|error| format!("failed to spawn worker thread: {error}"))?;
        match ready_receiver.recv() {
            Ok(Ok(())) => Ok(Self {
                timeout,
                inner: Mutex::new(WorkerInner {
                    sender: Some(sender),
                    handle: Some(handle),
                    poisoned: false,
                }),
            }),
            Ok(Err(message)) => {
                let _ = handle.join();
                Err(message)
            }
            Err(_) => {
                let _ = handle.join();
                Err("worker thread terminated during initialization".to_owned())
            }
        }
    }

    pub(crate) fn execute(
        &self,
        code: &str,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, String> {
        let mut inner = self.lock_inner();
        if inner.poisoned {
            return Err("worker is poisoned; recreate the tool to continue".to_owned());
        }
        let Some(sender) = inner.sender.clone() else {
            inner.poisoned = true;
            return Err("worker is poisoned; recreate the tool to continue".to_owned());
        };
        let (reply_sender, reply_receiver) = sync_channel(1);
        let request = Request::Execute {
            code: code.to_owned(),
            reply: reply_sender,
            cancellation: cancellation.clone(),
        };
        if sender.send(request).is_err() {
            inner.poison();
            return Err("worker is unavailable; worker is poisoned".to_owned());
        }
        match reply_receiver.recv_timeout(self.timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                match reply_receiver.recv_timeout(POISON_GRACE) {
                    Ok(result) => {
                        let mut outcome = result?;
                        outcome.timed_out = true;
                        if outcome.exception_type.is_empty() {
                            outcome.exception_type = "TimeoutError".to_owned();
                            outcome.exception_message = "python_eval timed out".to_owned();
                            outcome.exception_traceback = String::new();
                        }
                        Ok(outcome)
                    }
                    Err(_) => {
                        inner.poison();
                        Err(
                            "execution timed out and worker did not acknowledge within 250 ms grace window; worker is poisoned"
                                .to_owned(),
                        )
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                inner.poison();
                Err("worker terminated unexpectedly; worker is poisoned".to_owned())
            }
        }
    }

    pub(crate) fn is_poisoned(&self) -> bool {
        let inner = self.lock_inner();
        inner.poisoned || inner.sender.is_none()
    }

    fn lock_inner(&self) -> MutexGuard<'_, WorkerInner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl WorkerInner {
    fn poison(&mut self) {
        self.poisoned = true;
        self.sender = None;
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let inner = self
            .inner
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(sender) = inner.sender.take() {
            let _ = sender.send(Request::Shutdown);
        }
        if let Some(handle) = inner.handle.take() {
            let _ = handle.join();
        }
    }
}

fn worker_main(
    receiver: Receiver<Request>,
    ready_sender: SyncSender<Result<(), String>>,
    timeout: Duration,
) {
    let mut state = match WorkerState::initialize(timeout) {
        Ok(state) => state,
        Err(message) => {
            let _ = ready_sender.send(Err(message));
            return;
        }
    };
    if ready_sender.send(Ok(())).is_err() {
        state.shutdown();
        return;
    }
    let mut thread_state = unsafe { ffi::PyEval_SaveThread() };
    loop {
        let request = receiver.recv();
        unsafe { ffi::PyEval_RestoreThread(thread_state) };
        let Ok(request) = request else {
            break;
        };
        match request {
            Request::Shutdown => break,
            Request::Execute {
                code,
                reply,
                cancellation,
            } => {
                let result = state.execute(&code, &cancellation);
                let _ = reply.send(result);
            }
        }
        thread_state = unsafe { ffi::PyEval_SaveThread() };
    }
    state.shutdown();
}

struct WorkerState {
    stdlib_file: Option<File>,
    harness_globals: Option<*mut ffi::PyObject>,
    python_initialized: bool,
    timeout_secs: f64,
}

impl WorkerState {
    fn initialize(timeout: Duration) -> Result<Self, String> {
        let stdlib_file = create_stdlib_memfd()?;
        let archive_path = CString::new(format!("/proc/self/fd/{}", stdlib_file.as_raw_fd()))
            .map_err(|_| "stdlib archive path contains NUL byte".to_owned())?;
        initialize_interpreter(&archive_path)?;
        let mut state = Self {
            stdlib_file: Some(stdlib_file),
            harness_globals: None,
            python_initialized: true,
            timeout_secs: timeout.as_secs_f64(),
        };
        if let Err(message) = state.load_harness() {
            state.shutdown();
            return Err(message);
        }
        Ok(state)
    }

    fn execute(
        &mut self,
        code: &str,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, String> {
        let gil = unsafe { ffi::PyGILState_Ensure() };
        let result = {
            let _guard = CancellationGuard::install(cancellation.clone());
            self.call_harness(code)
        };
        unsafe { ffi::PyGILState_Release(gil) };
        result
    }

    fn call_harness(&self, code: &str) -> Result<ExecutionOutcome, String> {
        let Some(globals) = self.harness_globals else {
            return Err("harness globals are not initialized".to_owned());
        };
        let callable =
            unsafe { ffi::PyDict_GetItemString(globals, c"run".as_ptr()) };
        if callable.is_null() || unsafe { ffi::PyCallable_Check(callable) } == 0 {
            return Err("harness run entry point is missing".to_owned());
        }
        let timeout_object = OwnedPy::new(unsafe { ffi::PyFloat_FromDouble(self.timeout_seconds()) });
        if timeout_object.is_null() {
            return Err(take_python_error("create timeout argument"));
        }
        let code_object = OwnedPy::new(unsafe {
            ffi::PyUnicode_DecodeUTF8(
                code.as_ptr() as *const c_char,
                code.len() as ffi::PySsize,
                c"strict".as_ptr(),
            )
        });
        if code_object.is_null() {
            return Err(take_python_error("encode code argument"));
        }
        let args = OwnedPy::new(unsafe { ffi::PyTuple_New(2) });
        if args.is_null() {
            return Err(take_python_error("create harness arguments"));
        }
        if unsafe { ffi::PyTuple_SetItem(args.as_ptr(), 0, code_object.into_raw()) } != 0 {
            return Err(take_python_error("set code argument"));
        }
        if unsafe { ffi::PyTuple_SetItem(args.as_ptr(), 1, timeout_object.into_raw()) } != 0 {
            return Err(take_python_error("set timeout argument"));
        }
        let result = OwnedPy::new(unsafe {
            ffi::PyObject_Call(callable, args.as_ptr(), ptr::null_mut())
        });
        if result.is_null() {
            return Err(take_python_error("execute harness"));
        }
        let tuple = result.as_ptr();
        if unsafe { ffi::PyTuple_Size(tuple) } != 9 {
            return Err("harness returned a malformed result".to_owned());
        }
        Ok(ExecutionOutcome {
            has_result: tuple_bool(tuple, 0)?,
            result: tuple_string(tuple, 1)?,
            stdout: tuple_string(tuple, 2)?,
            stderr: tuple_string(tuple, 3)?,
            exception_type: tuple_string(tuple, 4)?,
            exception_message: tuple_string(tuple, 5)?,
            exception_traceback: tuple_string(tuple, 6)?,
            timed_out: tuple_bool(tuple, 7)?,
            cancelled: tuple_bool(tuple, 8)?,
        })
    }

    fn timeout_seconds(&self) -> f64 {
        self.timeout_secs
    }

    fn load_harness(&mut self) -> Result<(), String> {
        let globals = unsafe { ffi::PyDict_New() };
        if globals.is_null() {
            return Err(take_python_error("create harness globals"));
        }
        if let Err(message) = self.populate_harness(globals) {
            unsafe { ffi::Py_DecRef(globals) };
            return Err(message);
        }
        self.harness_globals = Some(globals);
        Ok(())
    }

    fn populate_harness(&self, globals: *mut ffi::PyObject) -> Result<(), String> {
        let builtins = unsafe { ffi::PyEval_GetBuiltins() };
        if builtins.is_null()
            || unsafe {
                ffi::PyDict_SetItemString(globals, c"__builtins__".as_ptr(), builtins)
            } != 0
        {
            return Err(take_python_error("install harness builtins"));
        }
        let cancel_check = OwnedPy::new(unsafe {
            ffi::PyCFunction_NewEx(
                &CANCEL_CHECK_METHOD.0 as *const ffi::PyMethodDef as *mut ffi::PyMethodDef,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        });
        if cancel_check.is_null() {
            return Err(take_python_error("create cancellation check"));
        }
        if unsafe {
            ffi::PyDict_SetItemString(
                globals,
                c"_python_eval_cancel_requested".as_ptr(),
                cancel_check.as_ptr(),
            )
        } != 0
        {
            return Err(take_python_error("install cancellation check"));
        }
        self.eval_source(globals, POLICY_SOURCE, POLICY_FILENAME, "policy")?;
        self.eval_source(globals, HARNESS_SOURCE, HARNESS_FILENAME, "harness")?;
        let callable =
            unsafe { ffi::PyDict_GetItemString(globals, c"run".as_ptr()) };
        if callable.is_null() || unsafe { ffi::PyCallable_Check(callable) } == 0 {
            return Err("harness does not define a callable run entry point".to_owned());
        }
        Ok(())
    }

    fn eval_source(
        &self,
        globals: *mut ffi::PyObject,
        source_text: &str,
        filename: &[u8],
        label: &str,
    ) -> Result<(), String> {
        let source = CString::new(source_text)
            .map_err(|_| format!("{label} source contains NUL byte"))?;
        let compiled = OwnedPy::new(unsafe {
            ffi::Py_CompileString(
                source.as_ptr(),
                filename.as_ptr() as *const c_char,
                ffi::PY_FILE_INPUT,
            )
        });
        if compiled.is_null() {
            return Err(take_python_error(&format!("compile {label}")));
        }
        let evaluated = OwnedPy::new(unsafe {
            ffi::PyEval_EvalCode(compiled.as_ptr(), globals, globals)
        });
        if evaluated.is_null() {
            return Err(take_python_error(&format!("load {label}")));
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        if self.python_initialized {
            unsafe {
                let _gil = ffi::PyGILState_Ensure();
                if let Some(globals) = self.harness_globals.take() {
                    ffi::Py_DecRef(globals);
                }
                ffi::PyErr_Clear();
                ffi::Py_FinalizeEx();
            }
            self.python_initialized = false;
        }
        self.stdlib_file = None;
    }
}

impl Drop for WorkerState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct OwnedPy(*mut ffi::PyObject);

impl OwnedPy {
    fn new(ptr: *mut ffi::PyObject) -> Self {
        Self(ptr)
    }

    fn as_ptr(&self) -> *mut ffi::PyObject {
        self.0
    }

    fn is_null(&self) -> bool {
        self.0.is_null()
    }

    fn into_raw(mut self) -> *mut ffi::PyObject {
        let ptr = self.0;
        self.0 = ptr::null_mut();
        ptr
    }
}

impl Drop for OwnedPy {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ffi::Py_DecRef(self.0) };
        }
    }
}

struct ConfigGuard {
    value: ffi::PyConfig,
}

impl ConfigGuard {
    fn isolated() -> Self {
        let mut value = MaybeUninit::<ffi::PyConfig>::uninit();
        unsafe {
            ffi::PyConfig_InitIsolatedConfig(value.as_mut_ptr());
            Self {
                value: value.assume_init(),
            }
        }
    }
}

impl Drop for ConfigGuard {
    fn drop(&mut self) {
        unsafe { ffi::PyConfig_Clear(&mut self.value) };
    }
}

fn create_stdlib_memfd() -> Result<File, String> {
    let fd = unsafe { ffi::memfd_create(c"python_eval_stdlib".as_ptr(), ffi::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(format!(
            "memfd_create failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(STDLIB_ARCHIVE)
        .map_err(|error| format!("write stdlib archive to memfd: {error}"))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| format!("rewind stdlib memfd: {error}"))?;
    Ok(file)
}

fn initialize_interpreter(archive_path: &CString) -> Result<(), String> {
    let init_result = {
        let mut guard = ConfigGuard::isolated();
        let config = &mut guard.value;
        config.isolated = 1;
        config.use_environment = 0;
        config.site_import = 0;
        config.write_bytecode = 0;
        config.parse_argv = 0;
        config.install_signal_handlers = 0;
        config.pathconfig_warnings = 0;
        config.safe_path = 1;
        config.user_site_directory = 0;
        let program_status = unsafe {
            ffi::PyConfig_SetBytesString(
                config,
                &mut config.program_name,
                c"python_eval".as_ptr(),
            )
        };
        unsafe { status_result(program_status, "set program name") }?;
        let mut decode_error: usize = 0;
        let decoded = unsafe { ffi::Py_DecodeLocale(archive_path.as_ptr(), &mut decode_error) };
        if decoded.is_null() {
            return Err(format!(
                "failed to decode stdlib archive path at byte {decode_error}"
            ));
        }
        let append_status = unsafe {
            ffi::PyWideStringList_Append(&mut config.module_search_paths, decoded)
        };
        unsafe { ffi::PyMem_RawFree(decoded as *mut c_void) };
        unsafe { status_result(append_status, "set stdlib module search path") }?;
        config.module_search_paths_set = 1;
        let init_status = unsafe { ffi::Py_InitializeFromConfig(&*config) };
        unsafe { status_result(init_status, "initialize CPython") }
    };
    if let Err(message) = init_result {
        if unsafe { ffi::Py_IsInitialized() } != 0 {
            unsafe { ffi::Py_FinalizeEx() };
        }
        return Err(message);
    }
    let version = unsafe { CStr::from_ptr(ffi::Py_GetVersion()) }.to_string_lossy();
    if !version.starts_with(SUPPORTED_VERSION) {
        unsafe { ffi::Py_FinalizeEx() };
        return Err(format!(
            "embedded CPython version '{version}' does not match supported version {SUPPORTED_VERSION}"
        ));
    }
    Ok(())
}

unsafe fn status_result(status: ffi::PyStatus, context: &str) -> Result<(), String> {
    if status.is_ok() {
        return Ok(());
    }
    let message = if status.err_msg.is_null() {
        format!("PyStatus error code {}", status._type)
    } else {
        unsafe { CStr::from_ptr(status.err_msg) }
            .to_string_lossy()
            .into_owned()
    };
    let function = if status.func.is_null() {
        "unknown".to_owned()
    } else {
        unsafe { CStr::from_ptr(status.func) }
            .to_string_lossy()
            .into_owned()
    };
    Err(format!("{context}: {message} ({function})"))
}

fn tuple_string(tuple: *mut ffi::PyObject, index: ffi::PySsize) -> Result<String, String> {
    let item = unsafe { ffi::PyTuple_GetItem(tuple, index) };
    if item.is_null() {
        unsafe { ffi::PyErr_Clear() };
        return Err("missing harness result field".to_owned());
    }
    let mut size: ffi::PySsize = 0;
    let pointer = unsafe { ffi::PyUnicode_AsUTF8AndSize(item, &mut size) };
    if pointer.is_null() {
        unsafe { ffi::PyErr_Clear() };
        return Err("harness result field is not a string".to_owned());
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer as *const u8, size as usize) };
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| "harness result field is not valid UTF-8".to_owned())
}

fn tuple_bool(tuple: *mut ffi::PyObject, index: ffi::PySsize) -> Result<bool, String> {
    let item = unsafe { ffi::PyTuple_GetItem(tuple, index) };
    if item.is_null() {
        unsafe { ffi::PyErr_Clear() };
        return Err("missing harness result field".to_owned());
    }
    let value = unsafe { ffi::PyObject_IsTrue(item) };
    if value < 0 {
        unsafe { ffi::PyErr_Clear() };
        return Err("harness result field is not a boolean".to_owned());
    }
    Ok(value != 0)
}

fn take_python_error(context: &str) -> String {
    unsafe {
        let mut error_type = ptr::null_mut();
        let mut error_value = ptr::null_mut();
        let mut error_traceback = ptr::null_mut();
        ffi::PyErr_Fetch(&mut error_type, &mut error_value, &mut error_traceback);
        if error_type.is_null() && error_value.is_null() {
            return format!("{context}: unknown Python error");
        }
        ffi::PyErr_NormalizeException(
            &mut error_type,
            &mut error_value,
            &mut error_traceback,
        );
        let type_name = object_attr_string(error_type, c"__name__".as_ptr())
            .unwrap_or_else(|| "Error".to_owned());
        let message = if error_value.is_null() {
            String::new()
        } else {
            let string = OwnedPy::new(ffi::PyObject_Str(error_value));
            if string.is_null() {
                ffi::PyErr_Clear();
                String::new()
            } else {
                object_string(string.as_ptr()).unwrap_or_default()
            }
        };
        if !error_type.is_null() {
            ffi::Py_DecRef(error_type);
        }
        if !error_value.is_null() {
            ffi::Py_DecRef(error_value);
        }
        if !error_traceback.is_null() {
            ffi::Py_DecRef(error_traceback);
        }
        ffi::PyErr_Clear();
        format!("{context}: {type_name}: {message}")
    }
}

unsafe fn object_attr_string(obj: *mut ffi::PyObject, name: *const c_char) -> Option<String> {
    if obj.is_null() {
        return None;
    }
    let attribute = unsafe { ffi::PyObject_GetAttrString(obj, name) };
    if attribute.is_null() {
        unsafe { ffi::PyErr_Clear() };
        return None;
    }
    let string = OwnedPy::new(unsafe { ffi::PyObject_Str(attribute) });
    unsafe { ffi::Py_DecRef(attribute) };
    if string.is_null() {
        unsafe { ffi::PyErr_Clear() };
        return None;
    }
    unsafe { object_string(string.as_ptr()) }
}

unsafe fn object_string(obj: *mut ffi::PyObject) -> Option<String> {
    if obj.is_null() {
        return None;
    }
    let mut size: ffi::PySsize = 0;
    let pointer = unsafe { ffi::PyUnicode_AsUTF8AndSize(obj, &mut size) };
    if pointer.is_null() {
        unsafe { ffi::PyErr_Clear() };
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer as *const u8, size as usize) };
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

struct SyncPyMethodDef(ffi::PyMethodDef);

unsafe impl Sync for SyncPyMethodDef {}

static CANCEL_CHECK_METHOD: SyncPyMethodDef = SyncPyMethodDef(ffi::PyMethodDef {
    ml_name: c"python_eval_cancel_requested".as_ptr(),
    ml_meth: Some(cancellation_requested),
    ml_flags: ffi::METH_NOARGS,
    ml_doc: ptr::null(),
});

thread_local! {
    static ACTIVE_CANCELLATION: RefCell<Option<CancellationToken>> = const { RefCell::new(None) };
}

struct CancellationGuard {
    previous: Option<CancellationToken>,
}

impl CancellationGuard {
    fn install(token: CancellationToken) -> Self {
        let previous = ACTIVE_CANCELLATION.with(|cell| cell.replace(Some(token)));
        Self { previous }
    }
}

impl Drop for CancellationGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        ACTIVE_CANCELLATION.with(|cell| {
            cell.replace(previous);
        });
    }
}

unsafe extern "C" fn cancellation_requested(
    _self: *mut ffi::PyObject,
    _args: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    let cancelled = ACTIVE_CANCELLATION.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|guard| guard.as_ref().map(CancellationToken::is_cancelled))
            .unwrap_or(false)
    });
    unsafe { ffi::PyBool_FromLong(cancelled as c_long) }
}
