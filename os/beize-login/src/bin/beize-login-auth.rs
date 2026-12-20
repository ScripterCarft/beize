//! `beize-login-auth` – the greeter's conversation with PAM (ADR 0036
//! §1.2), one process per connection (beize-login-auth.socket,
//! Accept=yes): systemd passes the connection as stdin. Only the greeter
//! (and root) may connect; the socket's mode says so and the kernel
//! confirms it (SO_PEERCRED).
//!
//! `Begin(name)` starts PAM for an account and gives its first question,
//! `Answer(text)` answers one, until PAM allows the account or not.
//! `Cancel()` ends a conversation. Once PAM allows it, this says so at once
//! (`opening`, more to come: the greeter goes while the desktop starts),
//! asks the supervisor to open the account's session and answers when the
//! desktop shows, or why it did not.
//!
//! A wrong password costs 2 s and five in a row lock the account for a
//! minute (pam_faildelay, pam_faillock in /usr/lib/pam.d/beize-login).

use std::os::fd::FromRawFd;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use beize_login::pam::{Conversation, Denial, Step};
use beize_login::{
    CONTROL, CONTROL_SOCKET, GREETER_USER, LOGIN, MAX_MESSAGE, PAM_LOGIN, is_person, uid_of,
};
use beize_varlink::json::{self, Json};
use beize_varlink::{Secret, call_message, read_message, write_message};

/// What a name that is no person's account costs, as a wrong password
/// does (pam_faildelay): the greeter is no faster way to try names.
const NOT_A_PERSON_DELAY: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
    // SAFETY: systemd passes the accepted connection as stdin
    // (StandardInput=socket); nothing else uses fd 0.
    let mut stream = unsafe { UnixStream::from_raw_fd(0) };
    match beize_varlink::peer_uid(&stream) {
        Ok(0) => {}
        Ok(uid) if Some(uid) == uid_of(GREETER_USER) => {}
        Ok(uid) => {
            eprintln!("beize-login-auth: uid {uid} is not the greeter");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("beize-login-auth: who is calling? {e}");
            return ExitCode::FAILURE;
        }
    }
    let mut talk: Option<(Conversation, String)> = None;
    loop {
        let request = match read_message(&mut stream, MAX_MESSAGE) {
            Ok(Some(request)) => request,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("beize-login-auth: {e}");
                return ExitCode::FAILURE;
            }
        };
        let reply = handle(&mut stream, &mut talk, request.expose());
        if write_message(&mut stream, reply.expose()).is_err() {
            return ExitCode::FAILURE;
        }
    }
}

fn handle(
    stream: &mut UnixStream,
    talk: &mut Option<(Conversation, String)>,
    request: &str,
) -> Secret {
    let Ok(request) = Json::parse(request, true) else {
        return error("org.varlink.service.InvalidParameter", "", &[]);
    };
    let object = request.object();
    let Some(params) = object.object("parameters") else {
        return error("org.varlink.service.InvalidParameter", "parameters", &[]);
    };
    match beize_varlink::method(object, LOGIN) {
        Some("Begin") => {
            *talk = None;
            let Some(name) = params.str("name") else {
                return error("org.varlink.service.InvalidParameter", "name", &[]);
            };
            if !is_person(name) {
                thread::sleep(NOT_A_PERSON_DELAY);
                return denied(Denial::Wrong, &[]);
            }
            match Conversation::begin(PAM_LOGIN, name) {
                Ok((conversation, step)) => {
                    *talk = Some((conversation, name.to_owned()));
                    after(stream, talk, step)
                }
                Err(e) => {
                    eprintln!("beize-login-auth: {e}");
                    denied(Denial::Failed(e), &[])
                }
            }
        }
        Some("Answer") => {
            let Some((conversation, _)) = talk.as_mut() else {
                return error(&format!("{LOGIN}.NoConversation"), "Begin first", &[]);
            };
            let Some(text) = params.str("text") else {
                return error("org.varlink.service.InvalidParameter", "text", &[]);
            };
            let step = conversation.answer(Secret::new(text.to_owned()));
            after(stream, talk, step)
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
fn after(stream: &mut UnixStream, talk: &mut Option<(Conversation, String)>, step: Step) -> Secret {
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
            let asked = talk.take().map(|(_, name)| name).unwrap_or_default();
            match result {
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
                Ok(name) => {
                    // A greeter gone meanwhile hears the end no more either.
                    let _ = write_message(stream, OPENING);
                    match open_session(&name) {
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
/// desktop shows its first frame, or why it did not.
fn open_session(name: &str) -> Result<(), String> {
    let mut stream =
        UnixStream::connect(CONTROL_SOCKET).map_err(|e| format!("{CONTROL_SOCKET}: {e}"))?;
    let call = call_message(
        CONTROL,
        "OpenSession",
        &format!("\"name\":{}", json::string(name)),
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
