//! `beize-login`: how a person gets from the screen to their desktop
//! (ADR 0036), like GDM. Its parts:
//!
//! - the supervisor `beize-login` (root, always running): starts the
//!   greeter, opens sessions on their own VTs and switches between them so
//!   that the console never shows, and brings the greeter back when a
//!   session ends;
//! - `beize-login-auth`, one process per request of the greeter: the
//!   conversation with PAM ([`pam`]); once it allows an account, it asks
//!   the supervisor to open its session. The lock screen asks the same
//!   program, for its own account only.
//!
//! All of it over Varlink, in /run/beize-login, which only root may write: a
//! socket there is the supervisor's, whoever connects to it.

pub mod pam;
pub mod peer;
pub mod recover;

/// The greeter's requests: sign in (`Begin`, `Answer`, `Cancel`). 0660
/// root:beize-greeter; one `beize-login-auth` per connection.
pub const GREETER_SOCKET: &str = "/run/beize-login/greeter";
pub const LOGIN: &str = "io.beize.Login";

/// The same for the lock screen, 0666: whoever asks, asks for their own
/// account; one connection at a time per user.
pub const UNLOCK_SOCKET: &str = "/run/beize-login/unlock";

/// `beize-login-auth` asks the supervisor to open a session here. Root only.
pub const CONTROL_SOCKET: &str = "/run/beize-login/control";
pub const CONTROL: &str = "io.beize.LoginControl";

/// Compositors – the greeter's and each session's – tell the supervisor
/// that they are prepared while not in front (`Prepared`: switch to me
/// now), that they show their first frame (`Ready`), the greeter's also that no
/// screen is connected (`NoScreen`). Anyone may connect; the
/// supervisor knows the caller from the kernel (SO_PEERCRED).
pub const SESSION_SOCKET: &str = "/run/beize-login/session";
pub const SESSION: &str = "io.beize.Session";

/// The PAM service that checks a password at the greeter
/// (/usr/lib/pam.d/beize-login).
pub const PAM_LOGIN: &str = "beize-login";
/// And at the lock screen (/usr/lib/pam.d/beize-unlock).
pub const PAM_UNLOCK: &str = "beize-unlock";

/// The system user the greeter runs as.
pub const GREETER_USER: &str = "beize-greeter";

/// The longest message any side reads.
pub const MAX_MESSAGE: usize = 16 * 1024;

/// Accounts of people start here (systemd's UID_MIN for regular users);
/// below are system users and root, which never sign in at the greeter.
pub const FIRST_PERSON_UID: u32 = 1000;
/// Above: systemd's dynamic and container users.
pub const LAST_PERSON_UID: u32 = 59999;

/// `struct passwd` (pwd.h), as far as read here.
#[repr(C)]
struct Passwd {
    name: *mut std::ffi::c_char,
    password: *mut std::ffi::c_char,
    uid: u32,
    gid: u32,
    gecos: *mut std::ffi::c_char,
    dir: *mut std::ffi::c_char,
    shell: *mut std::ffi::c_char,
}

unsafe extern "C" {
    fn getpwnam_r(
        name: *const std::ffi::c_char,
        pwd: *mut Passwd,
        buf: *mut std::ffi::c_char,
        len: usize,
        result: *mut *mut Passwd,
    ) -> std::ffi::c_int;
    fn getpwuid_r(
        uid: u32,
        pwd: *mut Passwd,
        buf: *mut std::ffi::c_char,
        len: usize,
        result: *mut *mut Passwd,
    ) -> std::ffi::c_int;
}

/// The user ID of the account `name` (NSS: /etc/passwd and the user
/// records of ADR 0019), if there is one.
pub fn uid_of(name: &str) -> Option<u32> {
    let name = std::ffi::CString::new(name).ok()?;
    let mut buf = vec![0 as std::ffi::c_char; 16 * 1024];
    // SAFETY: zeroed out structure for getpwnam_r to fill.
    let mut pwd: Passwd = unsafe { std::mem::zeroed() };
    let mut result = std::ptr::null_mut();
    // SAFETY: a NUL-ended name, a buffer of the given length, valid out
    // pointers; reentrant, so threads may call it.
    let r = unsafe {
        getpwnam_r(
            name.as_ptr(),
            &mut pwd,
            buf.as_mut_ptr(),
            buf.len(),
            &mut result,
        )
    };
    (r == 0 && !result.is_null()).then_some(pwd.uid)
}

/// The name of the account with the user ID `uid`, if there is one.
pub fn name_of(uid: u32) -> Option<String> {
    let mut buf = vec![0 as std::ffi::c_char; 16 * 1024];
    // SAFETY: zeroed out structure for getpwuid_r to fill.
    let mut pwd: Passwd = unsafe { std::mem::zeroed() };
    let mut result = std::ptr::null_mut();
    // SAFETY: a buffer of the given length, valid out pointers; reentrant.
    let r = unsafe { getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result) };
    if r != 0 || result.is_null() || pwd.name.is_null() {
        return None;
    }
    // SAFETY: found, the name is a NUL-ended string in `buf`.
    let name = unsafe { std::ffi::CStr::from_ptr(pwd.name) };
    name.to_str().ok().map(str::to_owned)
}

/// Whether `name` is a person's account: one that may sign in at the
/// greeter, not root or a system user.
pub fn is_person(name: &str) -> bool {
    beize_accounts::is_name(name)
        && uid_of(name).is_some_and(|uid| (FIRST_PERSON_UID..=LAST_PERSON_UID).contains(&uid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_ids_lead_to_each_other() {
        assert_eq!(name_of(0).as_deref(), Some("root"));
        assert_eq!(uid_of("root"), Some(0));
        assert!(!is_person("root"));
    }
}
