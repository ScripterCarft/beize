//! The conversation with `beize-login-auth` on the greeter's socket
//! (io.beize.Login, ADR 0036 §1.2), without waiting: the screen keeps
//! drawing while PAM decides (2 s for a wrong password) and while the
//! desktop starts.

use std::os::fd::BorrowedFd;
use std::path::Path;

use beize_login::{GREETER_SOCKET, LOGIN, MAX_MESSAGE, UNLOCK_SOCKET};
use beize_varlink::json::{self, Json};
use beize_varlink::{Replies, call_message};
use tracing::warn;
use zeroize::Zeroizing;

/// What `beize-login-auth` said.
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// PAM asks something more in this conversation.
    Ask {
        /// Not shown as typed: a password, not a code.
        secret: bool,
        text: String,
        notes: Vec<String>,
    },
    /// PAM allowed it; the desktop starts.
    Opening,
    /// The desktop shows.
    SignedIn,
    /// The lock screen's end: the password was right.
    Unlocked,
    Wrong {
        notes: Vec<String>,
    },
    NotNow {
        notes: Vec<String>,
    },
    Failed {
        reason: String,
    },
    SessionFailed {
        reason: String,
    },
}

#[derive(Default)]
pub struct Talk {
    /// The lock screen's: for the account this runs as, on one connection
    /// for all tries – another is refused while PAM still counts the one
    /// before (beize-unlock.socket).
    unlock: bool,
    replies: Option<Replies>,
    /// How many calls on this connection have no answer yet, and how many of
    /// those were cancelled: their answers, the next to come, count for
    /// nothing. A password being checked as the computer went to sleep would
    /// else unlock for whoever wakes it.
    unanswered: usize,
    cancelled: usize,
    /// The password typed before PAM asked for it: sent once it asks.
    pending: Option<Zeroizing<String>>,
    /// PAM asked, and waits for the field.
    asking: bool,
    /// What PAM said with a question answered at once: shown with what
    /// comes next. pam_faillock says the account is locked before PAM asks
    /// for the password (preauth), not after.
    unseen: Vec<String>,
}

impl Talk {
    /// The lock screen's.
    pub fn unlocking() -> Talk {
        Talk {
            unlock: true,
            ..Talk::default()
        }
    }

    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.replies.as_ref().map(Replies::fd)
    }

    pub fn asking(&self) -> bool {
        self.asking
    }

    /// A new conversation for `name`; `answer` goes to PAM's first
    /// question.
    pub fn begin(&mut self, name: &str, answer: Zeroizing<String>) -> Result<(), String> {
        self.start(name, false)?;
        self.pending = Some(answer);
        Ok(())
    }

    /// A new conversation for `name`, whose password is forgotten: it asks
    /// for the recovery key first, then for a new password.
    pub fn recover(&mut self, name: &str) -> Result<(), String> {
        self.start(name, true)
    }

    fn start(&mut self, name: &str, recover: bool) -> Result<(), String> {
        self.cancel();
        let (socket, mut params) = if self.unlock {
            (UNLOCK_SOCKET, Vec::new())
        } else {
            let name = format!("\"name\":{}", json::string(name));
            (GREETER_SOCKET, vec![name])
        };
        if recover {
            params.push("\"recover\":true".into());
        }
        let params = params.join(",");
        let call = call_message(LOGIN, "Begin", &params);
        match &mut self.replies {
            Some(replies) => replies.call(call.expose()),
            None => {
                (self.unanswered, self.cancelled) = (0, 0);
                Replies::send(Path::new(socket), call.expose(), MAX_MESSAGE)
                    .map(|replies| self.replies = Some(replies))
            }
        }
        .map_err(|e| {
            self.replies = None;
            format!("{socket}: {e}")
        })?;
        self.unanswered += 1;
        Ok(())
    }

    /// The answer to the question PAM asks.
    pub fn answer(&mut self, answer: &str) -> Result<(), String> {
        self.asking = false;
        let replies = self.replies.as_mut().ok_or("no conversation")?;
        let params =
            beize_varlink::Secret::concat(&["\"text\":", json::secret_string(answer).expose()]);
        let call = call_message(LOGIN, "Answer", params.expose());
        replies.call(call.expose()).map_err(|e| e.to_string())?;
        self.unanswered += 1;
        Ok(())
    }

    /// The conversation ends: closing the connection ends its process; the
    /// lock screen's ends with the next `begin`, and what it still answers is
    /// not heard.
    pub fn cancel(&mut self) {
        if !self.unlock {
            self.replies = None;
        }
        self.cancelled = self.unanswered;
        self.pending = None;
        self.asking = false;
        self.unseen.clear();
    }

    /// What came; a question is answered with the pending password at
    /// once and not reported.
    pub fn heard(&mut self) -> Vec<Heard> {
        let Some(replies) = self.replies.as_mut() else {
            return Vec::new();
        };
        let (messages, closed) = match replies.take() {
            Ok(taken) => taken,
            Err(e) => {
                warn!("beize-login-auth: {e}");
                self.replies = None;
                self.cancel();
                return vec![Heard::Failed {
                    reason: e.to_string(),
                }];
            }
        };
        let mut heard = Vec::new();
        for message in messages {
            // The greeter's `Opening`, more to come, is none of these: its
            // connection ends with `cancel`.
            self.unanswered = self.unanswered.saturating_sub(1);
            if self.cancelled > 0 {
                self.cancelled -= 1;
                continue;
            }
            match parse(message.expose()) {
                Ok(Heard::Ask {
                    secret,
                    text,
                    notes,
                }) => match self.pending.take() {
                    Some(answer) => {
                        self.unseen.extend(notes);
                        if let Err(e) = self.answer(&answer) {
                            heard.push(Heard::Failed { reason: e });
                        }
                    }
                    None => {
                        self.asking = true;
                        heard.push(with_unseen(
                            &mut self.unseen,
                            Heard::Ask {
                                secret,
                                text,
                                notes,
                            },
                        ));
                    }
                },
                Ok(other) => heard.push(with_unseen(&mut self.unseen, other)),
                Err(reason) => heard.push(Heard::Failed { reason }),
            }
        }
        if closed {
            self.replies = None;
            if heard.is_empty() {
                heard.push(Heard::Failed {
                    reason: "beize-login-auth ended".into(),
                });
            }
        }
        heard
    }
}

/// One reply of `beize-login-auth`.
fn parse(message: &str) -> Result<Heard, String> {
    let reply = Json::parse(message, true)?;
    let reply = reply.object();
    let params = reply.object("parameters");
    let notes = params.map_or_else(Vec::new, |p| p.strs("notes"));
    let reason = || {
        params
            .and_then(|p| p.str("reason"))
            .unwrap_or_default()
            .to_owned()
    };
    if let Some(error) = reply.str("error") {
        let name = error.strip_prefix(LOGIN).and_then(|e| e.strip_prefix('.'));
        return Ok(match name {
            Some("Wrong") => Heard::Wrong { notes },
            Some("NotNow") => Heard::NotNow { notes },
            Some("SessionFailed") => Heard::SessionFailed { reason: reason() },
            _ => Heard::Failed {
                reason: format!("{error}: {}", reason()),
            },
        });
    }
    match params.and_then(|p| p.str("state")) {
        Some("ask") => Ok(Heard::Ask {
            secret: params.and_then(|p| p.bool("secret")).unwrap_or(true),
            text: params
                .and_then(|p| p.str("text"))
                .unwrap_or_default()
                .to_owned(),
            notes,
        }),
        Some("opening") => Ok(Heard::Opening),
        Some("signedIn") => Ok(Heard::SignedIn),
        Some("unlocked") => Ok(Heard::Unlocked),
        other => Err(format!("an answer it does not know: {other:?}")),
    }
}

/// `heard` with the notes not shown yet before its own.
fn with_unseen(unseen: &mut Vec<String>, heard: Heard) -> Heard {
    let earlier = std::mem::take(unseen);
    let joined = |notes: Vec<String>| earlier.iter().cloned().chain(notes).collect();
    match heard {
        Heard::Ask {
            secret,
            text,
            notes,
        } => Heard::Ask {
            secret,
            text,
            notes: joined(notes),
        },
        Heard::Wrong { notes } => Heard::Wrong {
            notes: joined(notes),
        },
        Heard::NotNow { notes } => Heard::NotNow {
            notes: joined(notes),
        },
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// pam_faillock's lock is said before the password is asked for and
    /// answered at once: the refusal after it shows it.
    #[test]
    fn notes_before_an_answered_question_come_with_the_refusal() {
        let mut unseen = vec![
            "The account is locked due to 5 failed logins.".to_owned(),
            "(1 minute left to unlock)".to_owned(),
        ];
        assert_eq!(
            with_unseen(&mut unseen, Heard::Wrong { notes: vec![] }),
            Heard::Wrong {
                notes: vec![
                    "The account is locked due to 5 failed logins.".into(),
                    "(1 minute left to unlock)".into()
                ]
            }
        );
        assert!(unseen.is_empty());
        assert_eq!(
            with_unseen(&mut unseen, Heard::Wrong { notes: vec![] }),
            Heard::Wrong { notes: vec![] }
        );
    }

    /// The lock screen's password is being checked as the computer goes to
    /// sleep: the answer opens nothing, that to the next try does.
    #[test]
    fn a_cancelled_try_answers_nothing() {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        let (ours, mut theirs) = UnixStream::pair().expect("a socket pair");
        let mut talk = Talk {
            replies: Some(Replies::on(ours, "", MAX_MESSAGE).expect("replies")),
            ..Talk::unlocking()
        };
        let ask =
            "{\"parameters\":{\"state\":\"ask\",\"secret\":true,\"text\":\"\",\"notes\":[]}}\0";
        let unlocked = "{\"parameters\":{\"state\":\"unlocked\",\"notes\":[]}}\0";
        let mut says = |what: &str| theirs.write_all(what.as_bytes()).expect("said");
        let password = || Zeroizing::new("x".to_owned());
        talk.begin("", password()).expect("begun");
        says(ask);
        assert_eq!(talk.heard(), []);
        talk.cancel();
        says(unlocked);
        assert_eq!(talk.heard(), []);
        // Cancelled before PAM asked: its question gets no answer.
        talk.begin("", password()).expect("begun");
        talk.cancel();
        talk.begin("", password()).expect("begun");
        says(ask);
        assert_eq!((talk.heard(), talk.asking()), (vec![], false));
        says(ask);
        says(unlocked);
        assert_eq!(talk.heard(), [Heard::Unlocked]);
    }

    #[test]
    fn reads_what_the_conversation_says() {
        assert_eq!(
            parse(r#"{"parameters":{"state":"ask","secret":true,"text":"Password: ","notes":[]}}"#),
            Ok(Heard::Ask {
                secret: true,
                text: "Password: ".into(),
                notes: vec![]
            })
        );
        assert_eq!(
            parse(r#"{"parameters":{"state":"opening"},"continues":true}"#),
            Ok(Heard::Opening)
        );
        assert_eq!(
            parse(r#"{"parameters":{"state":"unlocked","notes":[]}}"#),
            Ok(Heard::Unlocked)
        );
        assert_eq!(
            parse(r#"{"parameters":{"state":"signedIn","notes":[]}}"#),
            Ok(Heard::SignedIn)
        );
        assert_eq!(
            parse(
                r#"{"error":"io.beize.Login.Wrong","parameters":{"reason":"","notes":["locked"]}}"#
            ),
            Ok(Heard::Wrong {
                notes: vec!["locked".into()]
            })
        );
        assert_eq!(
            parse(
                r#"{"error":"io.beize.Login.SessionFailed","parameters":{"reason":"x","notes":[]}}"#
            ),
            Ok(Heard::SessionFailed { reason: "x".into() })
        );
        assert!(parse(r#"{"parameters":{"state":"what"}}"#).is_err());
    }
}
