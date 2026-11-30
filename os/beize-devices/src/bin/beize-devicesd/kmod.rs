//! libkmod on the running kernel's modules (`/usr/lib/modules/<release>`,
//! with its built-in ones), as udev and `lspci -k` open it: which module
//! takes a device.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;

#[link(name = "kmod")]
unsafe extern "C" {
    fn kmod_new(dirname: *const c_char, config_paths: *const *const c_char) -> *mut c_void;
    fn kmod_unref(ctx: *mut c_void) -> *mut c_void;
    fn kmod_module_new_from_lookup(
        ctx: *mut c_void,
        alias: *const c_char,
        list: *mut *mut c_void,
    ) -> c_int;
    fn kmod_list_next(list: *const c_void, curr: *const c_void) -> *mut c_void;
    fn kmod_module_get_module(entry: *const c_void) -> *mut c_void;
    fn kmod_module_unref(module: *mut c_void) -> *mut c_void;
    fn kmod_module_unref_list(list: *mut c_void) -> c_int;
    fn kmod_module_get_name(module: *const c_void) -> *const c_char;
    fn kmod_module_get_path(module: *const c_void) -> *const c_char;
}

/// A module libkmod found for an alias: its name and, unless it is built
/// into the kernel, its file.
pub struct Module {
    pub name: String,
    pub path: Option<String>,
}

/// A libkmod context.
pub struct Modules(*mut c_void);

impl Modules {
    pub fn new() -> Result<Modules, String> {
        // SAFETY: null asks for the running kernel's directory and the
        // default configuration; the context this returns is owned here.
        let ctx = unsafe { kmod_new(ptr::null(), ptr::null()) };
        if ctx.is_null() {
            return Err("kmod_new failed".into());
        }
        Ok(Modules(ctx))
    }

    /// The modules that take a device with `alias` (its modalias).
    pub fn lookup(&self, alias: &str) -> Vec<Module> {
        let Ok(alias) = CString::new(alias) else {
            return Vec::new();
        };
        let mut list = ptr::null_mut();
        // SAFETY: the context is alive; `alias` outlives the call; `list`
        // is a valid out-pointer, dropped below.
        let r = unsafe { kmod_module_new_from_lookup(self.0, alias.as_ptr(), &mut list) };
        if r < 0 || list.is_null() {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut entry = list;
        while !entry.is_null() {
            // SAFETY: `entry` is an entry of `list`, alive until the list
            // is dropped; the module's reference is dropped after use, its
            // strings copied before.
            unsafe {
                let module = kmod_module_get_module(entry);
                if !module.is_null() {
                    let text = |p: *const c_char| {
                        (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
                    };
                    if let Some(name) = text(kmod_module_get_name(module)) {
                        found.push(Module {
                            name,
                            path: text(kmod_module_get_path(module)),
                        });
                    }
                    kmod_module_unref(module);
                }
                entry = kmod_list_next(list, entry);
            }
        }
        // SAFETY: the list `lookup` made, dropped once with its references.
        unsafe { kmod_module_unref_list(list) };
        found
    }
}

impl Drop for Modules {
    fn drop(&mut self) {
        // SAFETY: the context `new` made, dropped once.
        unsafe { kmod_unref(self.0) };
    }
}
