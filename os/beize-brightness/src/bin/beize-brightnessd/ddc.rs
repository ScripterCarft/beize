//! A monitor's brightness over DDC/CI (VESA DDC/CI 1.1): messages to the
//! I²C address 0x37 on its connector's bus, one feature of them, 0x10
//! (Luminance, MCCS).
//!
//! Beize's own, not libddcutil (ADR 0035 §5): two messages of a fixed form
//! against a project of some 148,000 lines of C. The waits are the
//! standard's: a monitor answers 40 ms after a question, and takes the next
//! message 50 ms after a command. A monitor may miss a message or answer
//! that it is not ready; it is asked again, a few times.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

/// The monitor's address, 7 bits; as DDC/CI counts it in its checksums, 8
/// bits, to write (0x6e); the host's own (0x51), and the one a reply's
/// checksum begins with (0x50).
const ADDRESS: usize = 0x37;
const TO_MONITOR: u8 = 0x6e;
const HOST: u8 = 0x51;
const TO_HOST: u8 = 0x50;

/// The feature: Luminance.
const BRIGHTNESS: u8 = 0x10;

const BEFORE_ANSWER: Duration = Duration::from_millis(40);
const BETWEEN_MESSAGES: Duration = Duration::from_millis(50);
const TRIES: usize = 4;

/// `I2C_SLAVE` (`linux/i2c-dev.h`): the address this descriptor talks to.
const I2C_SLAVE: rustix::ioctl::Opcode = 0x0703;

/// What carries the messages: a bus, or a monitor made up for the tests.
pub trait Bus {
    fn write(&mut self, message: &[u8]) -> io::Result<()>;
    fn read(&mut self, reply: &mut [u8]) -> io::Result<()>;
    fn wait(&mut self, time: Duration);
}

/// A screen's I²C bus (`/dev/i2c-N`), for itself alone while it is open:
/// another process of the service waits its turn.
pub struct I2c(File);

impl I2c {
    pub fn open(device: &Path) -> io::Result<I2c> {
        let file = OpenOptions::new().read(true).write(true).open(device)?;
        file.lock()?;
        // SAFETY: I2C_SLAVE takes its argument as an integer, the address,
        // and touches no memory of ours.
        unsafe {
            let address = rustix::ioctl::IntegerSetter::<I2C_SLAVE>::new_usize(ADDRESS);
            rustix::ioctl::ioctl(&file, address)?;
        }
        Ok(I2c(file))
    }
}

impl Bus for I2c {
    // One call is one message on the bus, never a part of it (`i2c-dev.c`).
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        match self.0.write(message)? {
            n if n == message.len() => Ok(()),
            _ => Err(io::ErrorKind::WriteZero.into()),
        }
    }

    fn read(&mut self, reply: &mut [u8]) -> io::Result<()> {
        match self.0.read(reply)? {
            n if n == reply.len() => Ok(()),
            _ => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// The monitor's brightness and the most it takes. None if it does not
/// answer or has no such control.
pub fn brightness(bus: &mut impl Bus) -> Option<(u16, u16)> {
    let question = message([0x01, BRIGHTNESS]);
    for _ in 0..TRIES {
        let mut reply = [0; 11];
        let came = bus.write(&question).and_then(|()| {
            bus.wait(BEFORE_ANSWER);
            bus.read(&mut reply)
        });
        bus.wait(BETWEEN_MESSAGES);
        match came.ok().and_then(|()| answer(&reply)) {
            Some(Answer::Brightness(value, max)) => return Some((value, max)),
            Some(Answer::Unsupported) => return None,
            None => {}
        }
    }
    None
}

/// Sets the monitor's brightness; done once it takes the next message.
pub fn set_brightness(bus: &mut impl Bus, value: u16) -> io::Result<()> {
    let [high, low] = value.to_be_bytes();
    let command = message([0x03, BRIGHTNESS, high, low]);
    let mut done = Ok(());
    for _ in 0..TRIES {
        done = bus.write(&command);
        bus.wait(BETWEEN_MESSAGES);
        if done.is_ok() {
            break;
        }
    }
    done
}

/// A message to the monitor: from the host, its length, what it says and
/// the checksum, which counts the address too.
fn message<const N: usize>(says: [u8; N]) -> Vec<u8> {
    let mut message = vec![HOST, 0x80 | N as u8];
    message.extend_from_slice(&says);
    message.push(checksum(TO_MONITOR, &message));
    message
}

fn checksum(address: u8, bytes: &[u8]) -> u8 {
    bytes.iter().fold(address, |sum, byte| sum ^ byte)
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Brightness(u16, u16),
    /// The monitor has no brightness to set.
    Unsupported,
}

/// The answer to the question for the brightness; None if it is none – a
/// "not ready yet" (a message of no length), noise on the bus.
fn answer(reply: &[u8; 11]) -> Option<Answer> {
    let &[
        TO_MONITOR,
        0x88,
        0x02,
        result,
        BRIGHTNESS,
        _,
        m1,
        m0,
        v1,
        v0,
        sum,
    ] = reply
    else {
        return None;
    };
    if checksum(TO_HOST, &reply[..10]) != sum {
        return None;
    }
    let (max, value) = (u16::from_be_bytes([m1, m0]), u16::from_be_bytes([v1, v0]));
    // Some say "no error" for what they lack, with a range of nothing.
    if result != 0 || max == 0 {
        return Some(Answer::Unsupported);
    }
    Some(Answer::Brightness(value.min(max), max))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A monitor: its brightness, the messages it misses first, the
    /// answers it is not ready for.
    #[derive(Default)]
    struct Monitor {
        value: u16,
        max: u16,
        misses: usize,
        not_ready: usize,
        unsupported: bool,
        asked: bool,
        messages: usize,
        waited: Duration,
    }

    impl Bus for Monitor {
        fn write(&mut self, m: &[u8]) -> io::Result<()> {
            self.messages += 1;
            assert!(
                self.messages == 1 || self.waited >= BETWEEN_MESSAGES,
                "a message sooner than the standard allows"
            );
            self.waited = Duration::ZERO;
            if self.misses > 0 {
                self.misses -= 1;
                return Err(io::Error::from_raw_os_error(6));
            }
            match *m {
                [0x51, 0x82, 0x01, 0x10, 0xac] => self.asked = true,
                [0x51, 0x84, 0x03, 0x10, high, low, sum] => {
                    assert_eq!(sum, checksum(0x6e, &m[..6]));
                    self.value = u16::from_be_bytes([high, low]);
                }
                _ => panic!("no message of DDC/CI: {m:x?}"),
            }
            Ok(())
        }

        fn read(&mut self, reply: &mut [u8]) -> io::Result<()> {
            assert!(self.asked && self.waited >= BEFORE_ANSWER);
            if self.not_ready > 0 {
                self.not_ready -= 1;
                reply.fill(0);
                reply[..3].copy_from_slice(&[0x6e, 0x80, 0xbe]);
                return Ok(());
            }
            let [m1, m0] = self.max.to_be_bytes();
            let [v1, v0] = self.value.to_be_bytes();
            let result = u8::from(self.unsupported);
            reply[..10].copy_from_slice(&[0x6e, 0x88, 2, result, 0x10, 0, m1, m0, v1, v0]);
            reply[10] = checksum(0x50, &reply[..10]);
            Ok(())
        }

        fn wait(&mut self, time: Duration) {
            self.waited += time;
        }
    }

    fn monitor() -> Monitor {
        Monitor {
            value: 75,
            max: 100,
            ..Monitor::default()
        }
    }

    #[test]
    fn messages_are_the_standards() {
        assert_eq!(message([0x01, 0x10]), [0x51, 0x82, 0x01, 0x10, 0xac]);
        // 0x50 ^ 0x6e ^ 0x88 ^ 0x02 ^ 0x10 ^ 0x64 ^ 0x4b
        let reply = [0x6e, 0x88, 2, 0, 0x10, 0, 0, 100, 0, 75, 0x8b];
        assert_eq!(answer(&reply), Some(Answer::Brightness(75, 100)));
        let mut noise = reply;
        noise[9] = 76;
        assert_eq!(answer(&noise), None, "its checksum is wrong");
    }

    #[test]
    fn reads_and_sets() {
        let mut m = monitor();
        assert_eq!(brightness(&mut m), Some((75, 100)));
        set_brightness(&mut m, 30).unwrap();
        assert_eq!(brightness(&mut m), Some((30, 100)));
        // More than 255 steps.
        m.max = 1000;
        set_brightness(&mut m, 700).unwrap();
        assert_eq!(brightness(&mut m), Some((700, 1000)));
    }

    #[test]
    fn asks_again_when_a_message_is_missed() {
        let mut m = Monitor {
            misses: 1,
            not_ready: 2,
            ..monitor()
        };
        assert_eq!(brightness(&mut m), Some((75, 100)));
        m.misses = 3;
        set_brightness(&mut m, 10).unwrap();
        assert_eq!(m.value, 10);
    }

    #[test]
    fn a_monitor_without_it_has_none() {
        let mut silent = Monitor {
            misses: usize::MAX,
            ..monitor()
        };
        assert_eq!(brightness(&mut silent), None);
        assert_eq!(silent.messages, TRIES);
        assert!(set_brightness(&mut silent, 1).is_err());

        let mut lacks = Monitor {
            unsupported: true,
            ..monitor()
        };
        assert_eq!(brightness(&mut lacks), None);
        assert_eq!(lacks.messages, 1, "it said no: not asked again");

        let mut nothing = Monitor {
            max: 0,
            ..monitor()
        };
        assert_eq!(brightness(&mut nothing), None);
    }

    #[test]
    fn more_than_the_most_is_the_most() {
        let mut m = Monitor {
            value: 200,
            ..monitor()
        };
        assert_eq!(brightness(&mut m), Some((100, 100)));
    }
}
