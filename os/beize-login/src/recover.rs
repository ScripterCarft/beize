//! A forgotten password (ADR 0036 §8): the recovery key of this computer,
//! then a new password, twice. Questions of the same conversation as PAM's,
//! for the same account – the one the greeter names, or the lock screen's
//! caller's own –, and PAM still decides in the end, with the new password.
//!
//! The key opens the whole disk: whoever has it could set any password from
//! the recovery (ADR 0018). It is 256 random bits, so guessing is hopeless;
//! a wrong one still costs 3 s (`beize-tpm check-key`).

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use beize_accounts::{Client, validate_password};
use beize_varlink::Secret;

/// Where `beize-tpm check-key` answers (beize-key-check.socket).
const KEY_SOCKET: &str = "/run/beize-login/key";
/// Longer than the check may take (RuntimeMaxSec= there).
const KEY_LIMIT: Duration = Duration::from_secs(70);
/// pam_faillock's counts: the failures before are the forgotten password's.
const FAILURES: &str = "/run/faillock";

const KEY: &str = "Recovery key";
const NEW: &str = "New password";
const AGAIN: &str = "New password again";

/// What comes after an answer.
pub enum Next {
    Ask {
        /// Not shown as typed. The key is: 64 letters typed blind are no
        /// help to anyone, and the setup showed it the same way.
        secret: bool,
        text: &'static str,
        note: Option<String>,
    },
    /// The password is set: PAM gets it.
    Set(Secret),
    /// Something did not work; the conversation ends.
    Failed(String),
}

pub enum Recover {
    Key,
    New,
    Again(Secret),
}

impl Recover {
    /// The first question.
    pub fn begin() -> (Recover, Next) {
        (Recover::Key, ask(KEY, None))
    }

    /// `answer` to the question asked, for the account `name`.
    pub fn answer(&mut self, name: &str, answer: Secret) -> Next {
        self.step(answer, is_key, |new| set(name, new))
    }

    fn step(
        &mut self,
        answer: Secret,
        is_key: impl FnOnce(&str) -> Result<bool, String>,
        set: impl FnOnce(&str) -> Result<(), String>,
    ) -> Next {
        match std::mem::replace(self, Recover::Key) {
            Recover::Key => match is_key(answer.expose()) {
                Ok(true) => {
                    *self = Recover::New;
                    ask(NEW, None)
                }
                Ok(false) => ask(KEY, Some("That is not this computer's recovery key.")),
                Err(e) => Next::Failed(e),
            },
            Recover::New => match validate_password(answer.expose()) {
                Ok(()) => {
                    *self = Recover::Again(answer);
                    ask(AGAIN, None)
                }
                Err(why) => {
                    *self = Recover::New;
                    ask(NEW, Some(&why))
                }
            },
            Recover::Again(new) if new.expose() == answer.expose() => match set(new.expose()) {
                Ok(()) => Next::Set(new),
                Err(e) => Next::Failed(e),
            },
            Recover::Again(_) => {
                *self = Recover::New;
                ask(NEW, Some("The passwords are not the same."))
            }
        }
    }
}

fn ask(text: &'static str, note: Option<&str>) -> Next {
    Next::Ask {
        secret: text != KEY,
        text,
        note: note.map(str::to_owned),
    }
}

/// Asks `beize-tpm check-key`.
fn is_key(typed: &str) -> Result<bool, String> {
    let failed = |e: std::io::Error| format!("the recovery key's check: {e}");
    let mut stream = UnixStream::connect(KEY_SOCKET).map_err(failed)?;
    stream.set_read_timeout(Some(KEY_LIMIT)).map_err(failed)?;
    stream.write_all(typed.as_bytes()).map_err(failed)?;
    stream.shutdown(Shutdown::Write).map_err(failed)?;
    let mut says = String::new();
    stream.read_to_string(&mut says).map_err(failed)?;
    match says.as_str() {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err("the recovery key could not be checked".into()),
    }
}

/// The new password, by the service that writes the accounts (root needs no
/// other proof there), and the account's failures forgotten.
fn set(name: &str, new: &str) -> Result<(), String> {
    Client::connect()?.reset_password(name, new, None)?;
    match std::fs::remove_file(format!("{FAILURES}/{name}")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            // PAM says so next, if they are too many: it is no failure here.
            eprintln!("beize-login-auth: {name}'s failures: {e}");
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(text: &str) -> Secret {
        Secret::new(text.into())
    }

    /// `answers` one after another; the questions and notes in between, and
    /// what was set.
    fn talk(answers: &[&str]) -> (Vec<String>, Option<String>) {
        let (mut recover, _) = Recover::begin();
        let mut said = Vec::new();
        for answer in answers {
            let next = recover.step(secret(answer), |typed| Ok(typed == "key"), |_| Ok(()));
            match next {
                Next::Ask { text, note, .. } => {
                    said.push(format!("{text}|{}", note.unwrap_or_default()));
                }
                Next::Set(new) => return (said, Some(new.expose().to_owned())),
                Next::Failed(e) => panic!("{e}"),
            }
        }
        (said, None)
    }

    /// Nothing is asked for a password, let alone set, before the key was
    /// right; and one refused leads back to the same question.
    #[test]
    fn only_the_key_leads_to_a_new_password() {
        let (said, set) = talk(&["other", "long enough", "long enough"]);
        assert!(
            said.iter()
                .all(|s| s.starts_with("Recovery key|That is not"))
        );
        assert_eq!((said.len(), set), (3, None));
        let (said, set) = talk(&["key", "short", "long enough", "another one"]);
        assert_eq!(said[0], "New password|");
        assert!(said[1].starts_with("New password|") && said[1].len() > 13);
        assert_eq!(said[2], "New password again|");
        assert_eq!(said[3], "New password|The passwords are not the same.");
        assert_eq!(set, None);
        let (_, set) = talk(&["key", "long enough", "long enough"]);
        assert_eq!(set.as_deref(), Some("long enough"));
    }

    /// The key again after a password that could not be set.
    #[test]
    fn a_failure_ends_it() {
        let mut recover = Recover::Again(secret("long enough"));
        let next = recover.step(secret("long enough"), |_| Ok(true), |_| Err("full".into()));
        assert!(matches!(next, Next::Failed(e) if e == "full"));
        assert!(matches!(recover, Recover::Key));
    }
}
