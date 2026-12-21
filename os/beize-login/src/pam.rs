//! PAM, which checks passwords for every login on Linux, as a conversation
//! in steps (like greetd): PAM runs on a thread of its own and blocks in
//! its questions; each question comes out as a [`Step`], each answer goes
//! back in. The greeter and the lock screen show the questions PAM asks –
//! a password, a hint from pam_faillock – instead of assuming them.
//!
//! libpam is loaded when first needed (dlopen), as systemd loads it: the
//! services link nothing they use only here, and the tests build on a host
//! without PAM's development files.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use beize_varlink::{Secret, wipe};

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_PERM_DENIED: c_int = 6;
const PAM_AUTH_ERR: c_int = 7;
const PAM_USER_UNKNOWN: c_int = 10;
const PAM_MAXTRIES: c_int = 11;
const PAM_NEW_AUTHTOK_REQD: c_int = 12;
const PAM_ACCT_EXPIRED: c_int = 13;
const PAM_CONV_ERR: c_int = 19;

const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;

/// pam_get_item's item: the account PAM checked, which a module may have
/// set otherwise than asked (its canonical name).
const PAM_USER: c_int = 2;

/// An empty password never passes, whatever a module would allow.
const PAM_DISALLOW_NULL_AUTHTOK: c_int = 1;

/// How long one step of PAM's may take: a module that hangs (a network
/// account's server gone) ends the conversation instead of the greeter
/// waiting for good. OpenSSH's LoginGraceTime, 120 s by default.
const STEP_LIMIT: Duration = Duration::from_secs(120);

/// A conversation of this process hangs in PAM (`hangs`).
static HANGS: AtomicBool = AtomicBool::new(false);

/// Whether a conversation of this process hangs in a PAM module, even one
/// gone already: its thread is still stuck, and only ending the process
/// ends it.
pub fn hangs() -> bool {
    HANGS.load(Ordering::Relaxed)
}

const RTLD_NOW: c_int = 2;
const LIBPAM: &CStr = c"libpam.so.0";

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    retcode: c_int,
}

type ConvFn =
    unsafe extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conv {
    conv: ConvFn,
    data: *mut c_void,
}

unsafe extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn malloc(size: usize) -> *mut c_void;
    fn free(memory: *mut c_void);
}

type StartFn =
    unsafe extern "C" fn(*const c_char, *const c_char, *const Conv, *mut *mut c_void) -> c_int;
/// pam_authenticate, pam_acct_mgmt, pam_end: a handle and flags (or a code).
type HandleFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type StrerrorFn = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
type GetItemFn = unsafe extern "C" fn(*mut c_void, c_int, *mut *const c_void) -> c_int;

/// libpam's functions this module calls.
struct Pam {
    start: StartFn,
    authenticate: HandleFn,
    acct_mgmt: HandleFn,
    end: HandleFn,
    strerror: StrerrorFn,
    get_item: GetItemFn,
}

fn pam() -> Result<&'static Pam, String> {
    static PAM: OnceLock<Result<Pam, String>> = OnceLock::new();
    PAM.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn load() -> Result<Pam, String> {
    // SAFETY: a library name; libpam has no constructors that matter here.
    let handle = unsafe { dlopen(LIBPAM.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        return Err("libpam.so.0 is not there".into());
    }
    let symbol = |name: &CStr| {
        // SAFETY: an open library and a NUL-ended name.
        let f = unsafe { dlsym(handle, name.as_ptr()) };
        if f.is_null() {
            Err(format!("libpam has no {}", name.to_string_lossy()))
        } else {
            Ok(f)
        }
    };
    // SAFETY: each symbol is the libpam function of that name, whose C
    // signature (pam_appl.h) the field's type spells out.
    unsafe {
        Ok(Pam {
            start: std::mem::transmute::<*mut c_void, StartFn>(symbol(c"pam_start")?),
            authenticate: std::mem::transmute::<*mut c_void, HandleFn>(symbol(
                c"pam_authenticate",
            )?),
            acct_mgmt: std::mem::transmute::<*mut c_void, HandleFn>(symbol(c"pam_acct_mgmt")?),
            end: std::mem::transmute::<*mut c_void, HandleFn>(symbol(c"pam_end")?),
            strerror: std::mem::transmute::<*mut c_void, StrerrorFn>(symbol(c"pam_strerror")?),
            get_item: std::mem::transmute::<*mut c_void, GetItemFn>(symbol(c"pam_get_item")?),
        })
    }
}

/// What PAM says next.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// A question; `secret`: not to be shown as typed (a password).
    /// `notes`: what PAM said since the last step (errors, hints).
    Ask {
        secret: bool,
        text: String,
        notes: Vec<String>,
    },
    /// The end: allowed – the account PAM checked, by the name PAM gives
    /// it (sshd and GDM read it back the same way) – or why not.
    Done {
        result: Result<String, Denial>,
        notes: Vec<String>,
    },
}

/// Why PAM said no, as the greeter tells it.
#[derive(Debug, PartialEq)]
pub enum Denial {
    /// PAM's authentication said no: a wrong password, no such account –
    /// the same to the person, as at every login (it does not tell which
    /// names exist) – or locked after failures, which pam_faillock's note
    /// says.
    Wrong,
    /// The account may not sign in now (account management: no logins
    /// while the system goes down, expired); the notes say why.
    NotNow,
    /// PAM itself failed: a broken stack, a missing module.
    Failed(String),
}

/// Where in PAM's steps a code came from.
#[derive(Clone, Copy)]
enum Phase {
    Authenticating,
    Accounting,
}

/// What PAM's code says, for its phase.
#[derive(Debug, PartialEq)]
enum Verdict {
    Allowed,
    Wrong,
    NotNow,
    Failed,
}

/// The stack (os/beize-login/pam/beize-login) keeps pam_unix's own code
/// (pam_faillock(8)'s second form): a wrong password or a lock is an
/// authentication error, anything else in authentication – the hash
/// unreadable (AUTHINFO_UNAVAIL), a module missing – is PAM failing, never
/// counted as a try and never shown as a wrong password.
fn verdict(phase: Phase, code: c_int) -> Verdict {
    match (phase, code) {
        (_, PAM_SUCCESS) => Verdict::Allowed,
        (Phase::Authenticating, PAM_AUTH_ERR | PAM_USER_UNKNOWN | PAM_MAXTRIES) => Verdict::Wrong,
        // pam_nologin says PAM_AUTH_ERR in account management too.
        (
            Phase::Accounting,
            PAM_AUTH_ERR | PAM_PERM_DENIED | PAM_ACCT_EXPIRED | PAM_NEW_AUTHTOK_REQD,
        ) => Verdict::NotNow,
        _ => Verdict::Failed,
    }
}

/// One conversation with PAM, for one account, until [`Step::Done`].
/// Dropped earlier, it ends: PAM's question is answered with an error.
pub struct Conversation {
    /// Gone first when dropped: PAM's thread, waiting for an answer, then
    /// gets none however often it asks.
    answers: Option<Sender<Option<Secret>>>,
    steps: Receiver<Step>,
    thread: Option<JoinHandle<()>>,
    /// How long a step may take (`STEP_LIMIT`).
    limit: Duration,
    /// PAM did not answer within it: its thread hangs in a module.
    hung: bool,
}

impl Conversation {
    /// Starts checking `user` with the PAM service `service`
    /// (/usr/lib/pam.d/<service>): its first question, or its answer.
    pub fn begin(service: &str, user: &str) -> Result<(Conversation, Step), String> {
        let pam = pam()?;
        let service = CString::new(service).map_err(|_| "a NUL in the service")?;
        let user = CString::new(user).map_err(|_| "a NUL in the name")?;
        let (answers, from_answers) = channel();
        let (to_steps, steps) = channel();
        let thread = thread::Builder::new()
            .name("pam".into())
            .spawn(move || talk(pam, &service, &user, to_steps, from_answers))
            .map_err(|e| format!("PAM's thread: {e}"))?;
        let mut conversation = Conversation {
            answers: Some(answers),
            steps,
            thread: Some(thread),
            limit: STEP_LIMIT,
            hung: false,
        };
        let first = conversation.next();
        Ok((conversation, first))
    }

    /// Answers the question of the last [`Step::Ask`].
    pub fn answer(&mut self, answer: Secret) -> Step {
        let sent = self.answers.as_ref().map(|a| a.send(Some(answer)));
        if !matches!(sent, Some(Ok(()))) {
            return gone();
        }
        self.next()
    }

    /// PAM hangs (`next`): its thread cannot be ended, only the process
    /// with it, which the caller then does.
    pub fn hung(&self) -> bool {
        self.hung
    }

    fn next(&mut self) -> Step {
        match self.steps.recv_timeout(self.limit) {
            Ok(step) => step,
            Err(RecvTimeoutError::Disconnected) => gone(),
            Err(RecvTimeoutError::Timeout) => {
                self.hung = true;
                HANGS.store(true, Ordering::Relaxed);
                Step::Done {
                    result: Err(Denial::Failed(format!(
                        "PAM did not answer within {} s",
                        self.limit.as_secs()
                    ))),
                    notes: Vec::new(),
                }
            }
        }
    }
}

fn gone() -> Step {
    Step::Done {
        result: Err(Denial::Failed("PAM's thread ended".into())),
        notes: Vec::new(),
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        // A question waiting for an answer gets none – now and every time
        // a module asks again – and PAM ends.
        drop(self.answers.take());
        // One that hangs would hang its caller too: it ends with the process.
        if self.hung {
            return;
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The conversation's side on PAM's thread, reached through `appdata`.
struct Talk {
    steps: Sender<Step>,
    answers: Receiver<Option<Secret>>,
    notes: Vec<String>,
}

fn talk(
    pam: &Pam,
    service: &CStr,
    user: &CStr,
    steps: Sender<Step>,
    answers: Receiver<Option<Secret>>,
) {
    let mut talk = Talk {
        steps,
        answers,
        notes: Vec::new(),
    };
    let conv = Conv {
        conv: converse,
        data: (&raw mut talk).cast(),
    };
    let mut handle = ptr::null_mut();
    // SAFETY: NUL-ended strings, a conversation that outlives the handle
    // (pam_end below, before `talk` goes), a valid out pointer.
    let mut code = unsafe { (pam.start)(service.as_ptr(), user.as_ptr(), &conv, &mut handle) };
    let mut phase = Phase::Authenticating;
    if code == PAM_SUCCESS {
        // SAFETY: the handle pam_start gave.
        code = unsafe { (pam.authenticate)(handle, PAM_DISALLOW_NULL_AUTHTOK) };
    }
    if code == PAM_SUCCESS {
        // Whether the account may sign in now: pam_nologin, pam_faillock's
        // reset, pam_unix's expiry.
        phase = Phase::Accounting;
        // SAFETY: as above.
        code = unsafe { (pam.acct_mgmt)(handle, PAM_DISALLOW_NULL_AUTHTOK) };
    }
    let result = match verdict(phase, code) {
        // SAFETY: the handle pam_start gave, still open.
        Verdict::Allowed => match unsafe { checked_user(pam, handle) } {
            Some(user) => Ok(user),
            None => Err(Denial::Failed("PAM names no account".into())),
        },
        Verdict::Wrong => Err(Denial::Wrong),
        Verdict::NotNow => Err(Denial::NotNow),
        Verdict::Failed => {
            // SAFETY: the handle (or null, which pam_strerror accepts) and
            // a code PAM returned; a static string.
            let text = unsafe { (pam.strerror)(handle, code) };
            let text = if text.is_null() {
                format!("PAM error {code}")
            } else {
                // SAFETY: a NUL-ended string of libpam's.
                unsafe { CStr::from_ptr(text) }
                    .to_string_lossy()
                    .into_owned()
            };
            Err(Denial::Failed(text))
        }
    };
    if !handle.is_null() {
        // SAFETY: the handle pam_start gave, ended once.
        unsafe { (pam.end)(handle, code) };
    }
    let notes = std::mem::take(&mut talk.notes);
    let _ = talk.steps.send(Step::Done { result, notes });
}

/// The account PAM checked (PAM_USER).
///
/// # Safety
/// `handle` is an open PAM handle.
unsafe fn checked_user(pam: &Pam, handle: *mut c_void) -> Option<String> {
    let mut item: *const c_void = ptr::null();
    // SAFETY: the caller's handle and a valid out pointer; the item stays
    // PAM's, read before pam_end.
    if unsafe { (pam.get_item)(handle, PAM_USER, &mut item) } != PAM_SUCCESS || item.is_null() {
        return None;
    }
    // SAFETY: PAM_USER is a NUL-ended string.
    let user = unsafe { CStr::from_ptr(item.cast::<c_char>()) };
    user.to_str().ok().map(str::to_owned)
}

/// PAM's conversation function: questions go out as steps, answers come
/// back from the conversation. Messages are an array of pointers (Linux-PAM).
unsafe extern "C" fn converse(
    count: c_int,
    messages: *mut *const Message,
    responses: *mut *mut Response,
    data: *mut c_void,
) -> c_int {
    let Ok(count) = usize::try_from(count) else {
        return PAM_CONV_ERR;
    };
    if count == 0 || messages.is_null() || responses.is_null() {
        return PAM_CONV_ERR;
    }
    // SAFETY: `data` is the Talk of `talk`, alive while PAM runs on its
    // thread, which is the only one calling back.
    let talk = unsafe { &mut *data.cast::<Talk>() };
    // SAFETY: an array PAM frees, each response's text with free().
    let replies = unsafe { calloc(count, size_of::<Response>()) }.cast::<Response>();
    if replies.is_null() {
        return PAM_BUF_ERR;
    }
    for i in 0..count {
        // SAFETY: PAM passes `count` messages.
        let message = unsafe { &**messages.add(i) };
        let text = if message.text.is_null() {
            String::new()
        } else {
            // SAFETY: a NUL-ended string of PAM's.
            unsafe { CStr::from_ptr(message.text) }
                .to_string_lossy()
                .into_owned()
        };
        match message.style {
            PAM_PROMPT_ECHO_OFF | PAM_PROMPT_ECHO_ON => {
                let step = Step::Ask {
                    secret: message.style == PAM_PROMPT_ECHO_OFF,
                    text,
                    notes: std::mem::take(&mut talk.notes),
                };
                let answer = match talk.steps.send(step) {
                    Ok(()) => talk.answers.recv().ok().flatten(),
                    Err(_) => None,
                };
                let Some(answer) = answer else {
                    // SAFETY: the replies so far, allocated here.
                    unsafe { abandon(replies, i) };
                    return PAM_CONV_ERR;
                };
                // SAFETY: room for the answer and its NUL, for PAM to free.
                let copy = unsafe { malloc(answer.expose().len() + 1) }.cast::<u8>();
                if copy.is_null() {
                    // SAFETY: as above.
                    unsafe { abandon(replies, i) };
                    return PAM_BUF_ERR;
                }
                let bytes = answer.expose().as_bytes();
                // SAFETY: `copy` holds len + 1 bytes.
                unsafe {
                    ptr::copy_nonoverlapping(bytes.as_ptr(), copy, bytes.len());
                    *copy.add(bytes.len()) = 0;
                    (*replies.add(i)).text = copy.cast();
                }
            }
            PAM_ERROR_MSG | PAM_TEXT_INFO => talk.notes.push(text),
            _ => {
                // SAFETY: as above.
                unsafe { abandon(replies, i) };
                return PAM_CONV_ERR;
            }
        }
    }
    // SAFETY: PAM's out pointer; it owns the array now.
    unsafe { *responses = replies };
    PAM_SUCCESS
}

/// Erases and frees the first `filled` replies and the array.
///
/// # Safety
/// `replies` from `converse`, with `filled` texts from malloc.
unsafe fn abandon(replies: *mut Response, filled: usize) {
    for i in 0..filled {
        // SAFETY: the caller's array.
        let text = unsafe { (*replies.add(i)).text };
        if !text.is_null() {
            // SAFETY: a NUL-ended copy made in `converse`.
            let len = unsafe { CStr::from_ptr(text) }.to_bytes().len();
            // SAFETY: as above, `len` bytes of it.
            wipe(unsafe { std::slice::from_raw_parts_mut(text.cast::<u8>(), len) });
            // SAFETY: from malloc.
            unsafe { free(text.cast()) };
        }
    }
    // SAFETY: from calloc.
    unsafe { free(replies.cast()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PAM_AUTHINFO_UNAVAIL` (security/_pam_types.h): the hash could not
    /// be read.
    const PAM_AUTHINFO_UNAVAIL: c_int = 9;

    #[test]
    fn a_code_means_what_its_phase_says() {
        let auth = Phase::Authenticating;
        let account = Phase::Accounting;
        assert_eq!(verdict(auth, PAM_SUCCESS), Verdict::Allowed);
        assert_eq!(verdict(account, PAM_SUCCESS), Verdict::Allowed);
        // A wrong password, and pam_faillock's lock (preauth).
        assert_eq!(verdict(auth, PAM_AUTH_ERR), Verdict::Wrong);
        assert_eq!(verdict(auth, PAM_USER_UNKNOWN), Verdict::Wrong);
        // PAM failing is never a wrong password.
        assert_eq!(verdict(auth, PAM_AUTHINFO_UNAVAIL), Verdict::Failed);
        assert_eq!(verdict(auth, PAM_PERM_DENIED), Verdict::Failed);
        assert_eq!(verdict(auth, PAM_BUF_ERR), Verdict::Failed);
        // pam_nologin, an expired account.
        assert_eq!(verdict(account, PAM_AUTH_ERR), Verdict::NotNow);
        assert_eq!(verdict(account, PAM_PERM_DENIED), Verdict::NotNow);
        assert_eq!(verdict(account, PAM_ACCT_EXPIRED), Verdict::NotNow);
        assert_eq!(verdict(account, PAM_BUF_ERR), Verdict::Failed);
    }

    /// A PAM that never answers, stuck in a module: the step ends as PAM
    /// failing once the limit passed, and the conversation goes without
    /// waiting for its thread.
    #[test]
    fn a_pam_that_hangs_ends_the_conversation() {
        let (done, finished) = channel();
        thread::spawn(move || {
            let (answers, _from_answers) = channel::<Option<Secret>>();
            let (to_steps, steps) = channel::<Step>();
            let (release, stuck) = channel::<()>();
            let pam = thread::spawn(move || {
                let _asks_nothing = to_steps;
                let _ = stuck.recv();
            });
            let mut conversation = Conversation {
                answers: Some(answers),
                steps,
                thread: Some(pam),
                limit: Duration::from_millis(50),
                hung: false,
            };
            let step = conversation.next();
            let hung = conversation.hung();
            drop(conversation);
            let _ = done.send((step, hung));
            drop(release);
        });
        let (step, hung) = finished
            .recv_timeout(Duration::from_secs(10))
            .expect("the conversation waited for a PAM that hangs");
        assert!(hung);
        assert!(matches!(
            step,
            Step::Done {
                result: Err(Denial::Failed(_)),
                ..
            }
        ));
    }
}
