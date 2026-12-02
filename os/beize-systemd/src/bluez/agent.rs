//! BlueZ' agent (`org.bluez.Agent1`): the questions a pairing asks the
//! user, and how the shell, BlueZ' default agent, takes BlueZ' calls.

use super::{Bluez, CANCELED, DEVICE, Event, REJECTED};
use crate::bus::{Incoming, Value};

/// What a pairing asks the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// Whether the device shows this code too (numeric comparison).
    Confirm(u32),
    /// Whether the device may pair, without a code ("just works", begun
    /// by the device).
    Authorize,
    /// A legacy device's PIN (before Bluetooth 2.1): up to 16 characters.
    PinCode,
    /// The six digits the device shows.
    Passkey,
    /// To type on the device: a legacy keyboard's PIN.
    ShowPinCode(String),
    /// To type on the device, with how many digits it has had so far.
    ShowPasskey { passkey: u32, entered: u16 },
}

impl Question {
    /// It only shows a code, to type on the device: answered at once, it
    /// stays until the pairing ends.
    pub fn shows(&self) -> bool {
        matches!(
            self,
            Question::ShowPinCode(_) | Question::ShowPasskey { .. }
        )
    }
}

/// A question about a device: answered with `Bluez::answer` and its id,
/// unless BlueZ withdraws it (`Event::Withdrawn`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: u32,
    pub device: String,
    pub question: Question,
}

/// The user's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Yes,
    /// Declined: the codes differ, or not this device.
    No,
    /// Dismissed.
    Cancel,
    PinCode(String),
    Passkey(u32),
}

/// A question the agent was asked: its id, its device, and the call to
/// answer – none for a code shown, answered at once.
pub(super) struct Asked {
    pub(super) id: u32,
    pub(super) device: String,
    pub(super) call: Option<Incoming>,
}

impl Bluez {
    /// A call to the agent.
    pub(super) fn asked(&mut self, call: Incoming, events: &mut Vec<Event>) {
        if Some(call.sender.as_str()) != self.followed.owner() {
            call.fail(REJECTED, "Only BlueZ asks the agent");
            return;
        }
        match call.member.as_str() {
            "Release" => {
                tracing::info!("Bluetooth agent released");
                call.reply(&[]);
            }
            "Cancel" => {
                call.reply(&[]);
                for asked in self.asks.drain(..) {
                    if let Some(call) = asked.call {
                        call.fail(CANCELED, "Cancelled by BlueZ");
                    }
                    events.push(Event::Withdrawn(asked.id));
                }
            }
            "AuthorizeService" => {
                let path = call.args.first().and_then(Value::as_str).unwrap_or("");
                if self.device(path).is_some_and(|d| d.paired) {
                    let path = path.to_owned();
                    call.reply(&[]);
                    self.set(&path, DEVICE, "Trusted", Value::Bool(true));
                } else {
                    tracing::info!("Bluetooth: a service refused to an unpaired device");
                    call.fail(REJECTED, "Not paired");
                }
            }
            member => {
                let Some((device, question)) = question(member, &call.args) else {
                    call.fail("org.freedesktop.DBus.Error.UnknownMethod", "No such method");
                    return;
                };
                // A code shown again (more digits typed) is the same question.
                let shown = question.shows();
                let again = self
                    .asks
                    .iter()
                    .find(|a| shown && a.call.is_none() && a.device == device)
                    .map(|a| a.id);
                let id = again.unwrap_or_else(|| {
                    let id = self.next_ask;
                    self.next_ask = self.next_ask.wrapping_add(1).max(1);
                    id
                });
                if shown {
                    call.reply(&[]);
                    if again.is_none() {
                        self.asks.push(Asked {
                            id,
                            device: device.clone(),
                            call: None,
                        });
                    }
                } else {
                    self.asks.push(Asked {
                        id,
                        device: device.clone(),
                        call: Some(call),
                    });
                }
                events.push(Event::Ask(Ask {
                    id,
                    device,
                    question,
                }));
            }
        }
    }
}

/// A call to Agent1: its device and question.
fn question(member: &str, args: &[Value]) -> Option<(String, Question)> {
    let device = args.first()?.as_str()?.to_owned();
    let number = |i: usize| args.get(i).and_then(Value::as_u64);
    let question = match member {
        "RequestConfirmation" => Question::Confirm(u32::try_from(number(1)?).ok()?),
        "RequestAuthorization" => Question::Authorize,
        "RequestPinCode" => Question::PinCode,
        "RequestPasskey" => Question::Passkey,
        "DisplayPinCode" => Question::ShowPinCode(args.get(1)?.as_str()?.to_owned()),
        "DisplayPasskey" => Question::ShowPasskey {
            passkey: u32::try_from(number(1)?).ok()?,
            entered: u16::try_from(number(2)?).ok()?,
        },
        _ => return None,
    };
    Some((device, question))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PODS: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

    #[test]
    fn reads_the_agents_questions() {
        let dev = Value::path(PODS);
        assert_eq!(
            question("RequestConfirmation", &[dev.clone(), Value::U32(42)]),
            Some((PODS.into(), Question::Confirm(42)))
        );
        assert_eq!(
            question(
                "DisplayPasskey",
                &[dev.clone(), Value::U32(123_456), Value::U16(2)]
            ),
            Some((
                PODS.into(),
                Question::ShowPasskey {
                    passkey: 123_456,
                    entered: 2
                }
            ))
        );
        assert!(
            question("DisplayPinCode", &[dev.clone(), Value::str("0000")])
                .is_some_and(|(_, q)| q.shows())
        );
        assert_eq!(
            question("RequestPinCode", std::slice::from_ref(&dev)),
            Some((PODS.into(), Question::PinCode))
        );
        // Wrong types or another method: not a question.
        assert_eq!(
            question("RequestConfirmation", &[dev.clone(), Value::str("42")]),
            None
        );
        assert_eq!(question("Unknown", &[dev]), None);
        assert_eq!(question("RequestAuthorization", &[]), None);
    }
}
