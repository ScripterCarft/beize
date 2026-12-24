//! `beize-login-auth` – a conversation with PAM (ADR 0036 §1.2), one
//! process per connection (Accept=yes): systemd passes the connection as
//! stdin, and the kernel says who is at its other end (SO_PEERCRED).
//!
//! At the greeter (beize-login-auth.socket) only the greeter and root may
//! ask, for any person's account. To unlock (`beize-login-auth unlock`,
//! beize-unlock.socket) a person's lock screen may ask (`peer`), for their
//! own account alone: it is the caller's, never one the request names. Any
//! other program is sent away at once: with one conversation per user at a
//! time, one that held it would keep the lock screen from unlocking. The end is then
//! `unlocked`, and no session opens.
//!
//! `Begin(name)` starts PAM for an account and gives its first question,
//! `Answer(text)` answers one, until PAM allows the account or not.
//! `Cancel()` ends a conversation. Once PAM allows it, this says so at once
//! (`opening`, more to come: the greeter goes while the desktop starts),
//! asks the supervisor to open the account's session and answers when the
//! desktop shows, or why it did not.
//!
//! A wrong password costs 2 s and five in a row lock the account for a
//! minute (pam_faildelay, pam_faillock in /usr/lib/pam.d/beize-login). A
//! step of PAM's that takes over 120 s – a module that hangs – fails the
//! conversation and ends this process with the module (`pam::STEP_LIMIT`).

use std::os::fd::FromRawFd;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use beize_login::pam::{Conversation, Denial, Step};
use beize_login::{
    CONTROL, CONTROL_SOCKET, GREETER_USER, LOGIN, MAX_MESSAGE, PAM_LOGIN, PAM_UNLOCK, is_person,
    name_of, peer, uid_of,
};
use beize_systemd::login::{slept, slept_since};
use beize_varlink::json::{self, Json};
use beize_varlink::{Secret, call_message, read_message, write_message};

/// What a name that is no person's account costs, as a wrong password
/// does (pam_faildelay): the greeter is no faster way to try names.
const NOT_A_PERSON_DELAY: Duration = Duration::from_secs(2);

/// The computer slept while the password was checked: whoever woke it is not
/// known to be the one who typed it.
const SLEPT_MEANWHILE: &str = "The computer was asleep. Please enter your password again.";

/// A conversation with PAM.
struct Talk {
    pam: Conversation,
    /// The account it is for.
    name: String,
    /// `slept` as it began: what it allows counts only without a sleep.
    slept: Duration,
}

/// Who asks, and so what for.
enum Caller {
    /// The greeter: signs in the account it names.
    Greeter,
    /// A person: unlocks their own session.
    Person(String),
}

/// The caller of `uid`, if it may ask here.
fn caller(stream: &UnixStream, uid: u32, unlock: bool) -> Option<Caller> {
    if unlock {
        return name_of(uid)
            .filter(|name| is_person(name) && peer::runs_in(stream, uid, &[peer::LOCK]))
            .map(Caller::Person);
    }
    (uid == 0 || Some(uid) == uid_of(GREETER_USER)).then_some(Caller::Greeter)
}

fn main() -> ExitCode {
    // SAFETY: systemd passes the accepted connection as stdin
    // (StandardInput=socket); nothing else uses fd 0.
    let mut stream = unsafe { UnixStream::from_raw_fd(0) };
    let unlock = std::env::args_os().nth(1).is_some_and(|a| a == "unlock");
    let caller = match beize_varlink::peer_uid(&stream) {
        Ok(uid) => match caller(&stream, uid, unlock) {
            Some(caller) => caller,
            None => {
                eprintln!("beize-login-auth: uid {uid} may not ask here");
                return ExitCode::FAILURE;
            }
        },
        Err(e) => {
            eprintln!("beize-login-auth: who is calling? {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut talk: Option<Talk> = None;
    loop {
        let request = match read_message(&mut stream, MAX_MESSAGE) {
            Ok(Some(request)) => request,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("beize-login-auth: {e}");
                return ExitCode::FAILURE;
            }
        };
        let reply = handle(&mut stream, &caller, &mut talk, request.expose());
        if write_message(&mut stream, reply.expose()).is_err() {
            return ExitCode::FAILURE;
        }
        // A module that hangs ends with this process, which the caller hears.
        if beize_login::pam::hangs() {
            eprintln!("beize-login-auth: PAM hangs: the conversation ends");
            return ExitCode::FAILURE;
        }
    }
}

fn handle(
    stream: &mut UnixStream,
    caller: &Caller,
    talk: &mut Option<Talk>,
    request: &str,
) -> Secret {
    let Ok(request) = Json::parse(request, true) else {
        return error("org.varlink.service.InvalidParameter", "", &[]);
    };
    let object = request.object();
    // Without any, a call may leave them out (varlinkctl does).
    let params = object.object("parameters");
    match beize_varlink::method(object, LOGIN) {
        Some("Begin") => {
            *talk = None;
            let (service, name) = match (caller, params.and_then(|p| p.str("name"))) {
                (Caller::Greeter, Some(name)) => (PAM_LOGIN, name),
                (Caller::Person(own), None) => (PAM_UNLOCK, own.as_str()),
                _ => return error("org.varlink.service.InvalidParameter", "name", &[]),
            };
            if !is_person(name) {
                thread::sleep(NOT_A_PERSON_DELAY);
                return denied(Denial::Wrong, &[]);
            }
            let slept = slept();
            match Conversation::begin(service, name) {
                Ok((pam, step)) => {
                    *talk = Some(Talk {
                        pam,
                        name: name.to_owned(),
                        slept,
                    });
                    after(stream, caller, talk, step)
                }
                Err(e) => {
                    eprintln!("beize-login-auth: {e}");
                    denied(Denial::Failed(e), &[])
                }
            }
        }
        Some("Answer") => {
            let Some(talking) = talk.as_mut() else {
                return error(&format!("{LOGIN}.NoConversation"), "Begin first", &[]);
            };
            let Some(text) = params.and_then(|p| p.str("text")) else {
                return error("org.varlink.service.InvalidParameter", "text", &[]);
            };
            let step = talking.pam.answer(Secret::new(text.to_owned()));
            after(stream, caller, talk, step)
        }
        Some("Cancel") => {
            *talk = None;
            Secret::new("{\"parameters\":{}}".into())
        }
        _ => error("org.varlink.service.MethodNotFound", "", &[]),
    }
}

/// PAM allowed the account; its desktop starts, and what became of it
/// follows.
const OPENING: &str = r#"{"parameters":{"state":"opening"},"continues":true}"#;

/// The reply to a step of PAM's; at its end, the session.
fn after(stream: &mut UnixStream, caller: &Caller, talk: &mut Option<Talk>, step: Step) -> Secret {
    match step {
        Step::Ask {
            secret,
            text,
            notes,
        } => Secret::new(format!(
            "{{\"parameters\":{{\"state\":\"ask\",\"secret\":{secret},\"text\":{},\"notes\":{}}}}}",
            json::string(&text),
            strings(&notes)
        )),
        Step::Done { result, notes } => {
            let (asked, began) = talk
                .take()
                .map_or_else(|| (String::new(), slept()), |t| (t.name, t.slept));
            match result {
                Ok(name) if slept_since(began) => {
                    eprintln!("beize-login-auth: the computer slept since {name}'s password");
                    denied(Denial::NotNow, &[SLEPT_MEANWHILE.into()])
                }
                // The account PAM checked, by its name: it may differ from
                // the one asked (a module's canonical name), and must still
                // be a person's.
                Ok(name) if !is_person(&name) => {
                    eprintln!("beize-login-auth: PAM allowed {name} for {asked}, no person");
                    denied(
                        Denial::Failed(format!("{name} is no person's account")),
                        &notes,
                    )
                }
                Ok(name) if let Caller::Person(own) = caller => {
                    if name != *own {
                        eprintln!("beize-login-auth: PAM allowed {name}, not {own}, who asked");
                        return denied(Denial::Failed("another account".into()), &notes);
                    }
                    eprintln!("beize-login-auth: {name} may unlock");
                    Secret::new(format!(
                        "{{\"parameters\":{{\"state\":\"unlocked\",\"notes\":{}}}}}",
                        strings(&notes)
                    ))
                }
                Ok(name) => {
                    // A greeter gone meanwhile hears the end no more either.
                    let _ = write_message(stream, OPENING);
                    match open_session(&name, began) {
                        Ok(()) => {
                            eprintln!("beize-login-auth: {name} signed in");
                            Secret::new(format!(
                                "{{\"parameters\":{{\"state\":\"signedIn\",\"notes\":{}}}}}",
                                strings(&notes)
                            ))
                        }
                        Err(reason) => {
                            eprintln!("beize-login-auth: {name}'s session: {reason}");
                            error(&format!("{LOGIN}.SessionFailed"), &reason, &notes)
                        }
                    }
                }
                Err(denial) => {
                    eprintln!("beize-login-auth: {asked} not allowed: {denial:?}");
                    denied(denial, &notes)
                }
            }
        }
    }
}

fn denied(denial: Denial, notes: &[String]) -> Secret {
    match denial {
        Denial::Wrong => error(&format!("{LOGIN}.Wrong"), "", notes),
        Denial::NotNow => error(&format!("{LOGIN}.NotNow"), "", notes),
        Denial::Failed(reason) => error(&format!("{LOGIN}.Failed"), &reason, notes),
    }
}

/// Asks the supervisor to open `name`'s session; it answers once the
/// desktop shows its first frame, or why it did not. `began`: `slept` as the
/// password was given; the session starts locked if the computer slept since.
fn open_session(name: &str, began: Duration) -> Result<(), String> {
    let mut stream =
        UnixStream::connect(CONTROL_SOCKET).map_err(|e| format!("{CONTROL_SOCKET}: {e}"))?;
    let call = call_message(
        CONTROL,
        "OpenSession",
        &format!(
            "\"name\":{},\"slept\":\"{}\"",
            json::string(name),
            began.as_nanos()
        ),
    );
    write_message(&mut stream, call.expose()).map_err(|e| format!("asking: {e}"))?;
    let reply = read_message(&mut stream, MAX_MESSAGE)
        .map_err(|e| format!("its answer: {e}"))?
        .ok_or("the supervisor closed the connection")?;
    let reply = Json::parse(reply.expose(), false)?;
    let reply = reply.object();
    match reply.str("error") {
        None => Ok(()),
        Some(error) => Err(reply
            .object("parameters")
            .and_then(|p| p.str("reason"))
            .map_or_else(|| error.to_owned(), str::to_owned)),
    }
}

fn error(name: &str, reason: &str, notes: &[String]) -> Secret {
    Secret::new(format!(
        "{{\"error\":{},\"parameters\":{{\"reason\":{},\"notes\":{}}}}}",
        json::string(name),
        json::string(reason),
        strings(notes)
    ))
}

fn strings(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|s| json::string(s)).collect();
    format!("[{}]", items.join(","))
}
