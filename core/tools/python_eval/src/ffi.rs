use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

#[repr(C)]
pub struct PyObject {
    _private: [u8; 0],
}

#[repr(C)]
pub struct PyThreadState {
    _private: [u8; 0],
}

pub type PySsize = isize;
pub type Wchar = c_int;
pub type PyGilState = c_int;

pub const PY_FILE_INPUT: c_int = 257;
pub const METH_NOARGS: c_int = 4;
pub const MFD_CLOEXEC: c_uint = 1;

#[repr(C)]
pub struct PyMethodDef {
    pub ml_name: *const c_char,
    pub ml_meth: Option<
        unsafe extern "C" fn(*mut PyObject, *mut PyObject) -> *mut PyObject,
    >,
    pub ml_flags: c_int,
    pub ml_doc: *const c_char,
}

#[repr(C)]
pub struct PyStatus {
    pub _type: c_int,
    pub func: *const c_char,
    pub err_msg: *const c_char,
    pub exitcode: c_int,
}

impl PyStatus {
    pub fn is_ok(&self) -> bool {
        self._type == 0
    }
}

#[repr(C)]
pub struct PyWideStringList {
    pub length: PySsize,
    pub items: *mut *mut Wchar,
}

#[repr(C)]
#[allow(dead_code)]
pub struct PyConfig {
    pub _config_init: c_int,
    pub isolated: c_int,
    pub use_environment: c_int,
    pub dev_mode: c_int,
    pub install_signal_handlers: c_int,
    pub use_hash_seed: c_int,
    pub hash_seed: c_ulong,
    pub faulthandler: c_int,
    pub tracemalloc: c_int,
    pub perf_profiling: c_int,
    pub remote_debug: c_int,
    pub import_time: c_int,
    pub code_debug_ranges: c_int,
    pub show_ref_count: c_int,
    pub dump_refs: c_int,
    pub dump_refs_file: *mut Wchar,
    pub malloc_stats: c_int,
    pub pymalloc_hugepages: c_int,
    pub filesystem_encoding: *mut Wchar,
    pub filesystem_errors: *mut Wchar,
    pub pycache_prefix: *mut Wchar,
    pub parse_argv: c_int,
    pub orig_argv: PyWideStringList,
    pub argv: PyWideStringList,
    pub xoptions: PyWideStringList,
    pub warnoptions: PyWideStringList,
    pub site_import: c_int,
    pub bytes_warning: c_int,
    pub warn_default_encoding: c_int,
    pub inspect: c_int,
    pub interactive: c_int,
    pub optimization_level: c_int,
    pub parser_debug: c_int,
    pub write_bytecode: c_int,
    pub verbose: c_int,
    pub quiet: c_int,
    pub user_site_directory: c_int,
    pub configure_c_stdio: c_int,
    pub buffered_stdio: c_int,
    pub stdio_encoding: *mut Wchar,
    pub stdio_errors: *mut Wchar,
    pub check_hash_pycs_mode: *mut Wchar,
    pub use_frozen_modules: c_int,
    pub safe_path: c_int,
    pub int_max_str_digits: c_int,
    pub thread_inherit_context: c_int,
    pub context_aware_warnings: c_int,
    pub cpu_count: c_int,
    pub lazy_imports: c_int,
    pub pathconfig_warnings: c_int,
    pub program_name: *mut Wchar,
    pub pythonpath_env: *mut Wchar,
    pub home: *mut Wchar,
    pub platlibdir: *mut Wchar,
    pub module_search_paths_set: c_int,
    pub module_search_paths: PyWideStringList,
    pub stdlib_dir: *mut Wchar,
    pub executable: *mut Wchar,
    pub base_executable: *mut Wchar,
    pub prefix: *mut Wchar,
    pub base_prefix: *mut Wchar,
    pub exec_prefix: *mut Wchar,
    pub base_exec_prefix: *mut Wchar,
    pub skip_source_first_line: c_int,
    pub run_command: *mut Wchar,
    pub run_module: *mut Wchar,
    pub run_filename: *mut Wchar,
    pub sys_path_0: *mut Wchar,
    pub _install_importlib: c_int,
    pub _init_main: c_int,
    pub _is_python_build: c_int,
}

unsafe extern "C" {
    pub fn PyConfig_InitIsolatedConfig(config: *mut PyConfig);
    pub fn PyConfig_Clear(config: *mut PyConfig);
    pub fn PyConfig_SetBytesString(
        config: *mut PyConfig,
        config_str: *mut *mut Wchar,
        value: *const c_char,
    ) -> PyStatus;
    pub fn PyWideStringList_Append(
        list: *mut PyWideStringList,
        item: *const Wchar,
    ) -> PyStatus;
    pub fn Py_DecodeLocale(arg: *const c_char, size: *mut usize) -> *mut Wchar;
    pub fn PyMem_RawFree(ptr: *mut c_void);
    pub fn Py_InitializeFromConfig(config: *const PyConfig) -> PyStatus;
    pub fn Py_FinalizeEx() -> c_int;
    pub fn Py_IsInitialized() -> c_int;
    pub fn Py_GetVersion() -> *const c_char;
    pub fn PyGILState_Ensure() -> PyGilState;
    pub fn PyGILState_Release(state: PyGilState);
    pub fn PyEval_SaveThread() -> *mut PyThreadState;
    pub fn PyEval_RestoreThread(state: *mut PyThreadState);
    pub fn PyEval_GetBuiltins() -> *mut PyObject;
    pub fn PyEval_EvalCode(
        code: *mut PyObject,
        globals: *mut PyObject,
        locals: *mut PyObject,
    ) -> *mut PyObject;
    pub fn PyDict_New() -> *mut PyObject;
    pub fn PyDict_SetItemString(
        dict: *mut PyObject,
        key: *const c_char,
        value: *mut PyObject,
    ) -> c_int;
    pub fn PyDict_GetItemString(dict: *mut PyObject, key: *const c_char) -> *mut PyObject;
    pub fn Py_CompileString(
        source: *const c_char,
        filename: *const c_char,
        start: c_int,
    ) -> *mut PyObject;
    pub fn PyCallable_Check(obj: *mut PyObject) -> c_int;
    pub fn PyCFunction_NewEx(
        ml: *mut PyMethodDef,
        self_obj: *mut PyObject,
        module: *mut PyObject,
    ) -> *mut PyObject;
    pub fn PyBool_FromLong(value: c_long) -> *mut PyObject;
    pub fn PyTuple_New(size: PySsize) -> *mut PyObject;
    pub fn PyTuple_SetItem(tuple: *mut PyObject, pos: PySsize, item: *mut PyObject) -> c_int;
    pub fn PyTuple_Size(tuple: *mut PyObject) -> PySsize;
    pub fn PyTuple_GetItem(tuple: *mut PyObject, pos: PySsize) -> *mut PyObject;
    pub fn PyUnicode_DecodeUTF8(
        bytes: *const c_char,
        size: PySsize,
        errors: *const c_char,
    ) -> *mut PyObject;
    pub fn PyUnicode_AsUTF8AndSize(obj: *mut PyObject, size: *mut PySsize) -> *const c_char;
    pub fn PyObject_Call(
        callable: *mut PyObject,
        args: *mut PyObject,
        kwargs: *mut PyObject,
    ) -> *mut PyObject;
    pub fn PyObject_IsTrue(obj: *mut PyObject) -> c_int;
    pub fn PyObject_Str(obj: *mut PyObject) -> *mut PyObject;
    pub fn PyObject_GetAttrString(obj: *mut PyObject, name: *const c_char) -> *mut PyObject;
    pub fn PyFloat_FromDouble(value: f64) -> *mut PyObject;
    pub fn PyErr_Clear();
    pub fn PyErr_Fetch(
        ptype: *mut *mut PyObject,
        pvalue: *mut *mut PyObject,
        ptraceback: *mut *mut PyObject,
    );
    pub fn PyErr_NormalizeException(
        ptype: *mut *mut PyObject,
        pvalue: *mut *mut PyObject,
        ptraceback: *mut *mut PyObject,
    );
    pub fn Py_DecRef(obj: *mut PyObject);
    pub fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    fn __errno_location() -> *mut c_int;
}

unsafe fn syscall6(
    number: isize,
    arg0: isize,
    arg1: isize,
    arg2: isize,
    arg3: isize,
    arg4: isize,
    arg5: isize,
) -> isize {
    let result: isize;
    unsafe {
        core::arch::asm!(
            "svc #0",
            inout("x0") arg0 => result,
            in("x1") arg1,
            in("x2") arg2,
            in("x3") arg3,
            in("x4") arg4,
            in("x5") arg5,
            in("x8") number,
            options(nostack),
        );
    }
    result
}

unsafe fn syscall_result(result: isize) -> isize {
    if (-4095..0).contains(&result) {
        unsafe {
            *__errno_location() = (-result) as c_int;
        }
        -1
    } else {
        result
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn preadv2(
    fd: c_int,
    iov: *const c_void,
    count: c_int,
    offset: i64,
    flags: c_int,
) -> isize {
    unsafe {
        if flags == 0 {
            if offset == -1 {
                return syscall_result(syscall6(
                    65,
                    fd as isize,
                    iov as isize,
                    count as isize,
                    0,
                    0,
                    0,
                ));
            }
            return syscall_result(syscall6(
                69,
                fd as isize,
                iov as isize,
                count as isize,
                offset as isize,
                (offset >> 32) as isize,
                0,
            ));
        }
        syscall_result(syscall6(
            286,
            fd as isize,
            iov as isize,
            count as isize,
            offset as isize,
            (offset >> 32) as isize,
            flags as isize,
        ))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pwritev2(
    fd: c_int,
    iov: *const c_void,
    count: c_int,
    offset: i64,
    flags: c_int,
) -> isize {
    unsafe {
        if flags == 0 {
            if offset == -1 {
                return syscall_result(syscall6(
                    66,
                    fd as isize,
                    iov as isize,
                    count as isize,
                    0,
                    0,
                    0,
                ));
            }
            return syscall_result(syscall6(
                70,
                fd as isize,
                iov as isize,
                count as isize,
                offset as isize,
                (offset >> 32) as isize,
                0,
            ));
        }
        syscall_result(syscall6(
            287,
            fd as isize,
            iov as isize,
            count as isize,
            offset as isize,
            (offset >> 32) as isize,
            flags as isize,
        ))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __clear_cache(start: *mut c_void, end: *mut c_void) {
    let mut ctr_el0: u64 = 0;
    unsafe {
        core::arch::asm!("mrs {}, ctr_el0", out(reg) ctr_el0, options(nostack, preserves_flags));
    }
    let start = start as usize as u64;
    let end = end as usize as u64;
    if ((ctr_el0 >> 28) & 1) == 0 {
        let line_size = 4u64 << ((ctr_el0 >> 16) & 15);
        let mut address = start & !(line_size - 1);
        while address < end {
            unsafe {
                core::arch::asm!("dc cvau, {}", in(reg) address, options(nostack, preserves_flags));
            }
            address += line_size;
        }
    }
    unsafe {
        core::arch::asm!("dsb ish", options(nostack, preserves_flags));
    }
    if ((ctr_el0 >> 29) & 1) == 0 {
        let line_size = 4u64 << (ctr_el0 & 15);
        let mut address = start & !(line_size - 1);
        while address < end {
            unsafe {
                core::arch::asm!("ic ivau, {}", in(reg) address, options(nostack, preserves_flags));
            }
            address += line_size;
        }
        unsafe {
            core::arch::asm!("dsb ish", options(nostack, preserves_flags));
        }
    }
    unsafe {
        core::arch::asm!("isb sy", options(nostack, preserves_flags));
    }
}
