//! `beize-tpm check-key` – whether a text is this computer's recovery key,
//! for a forgotten password at the greeter and the lock screen (ADR 0036
//! §8). One process per connection of beize-key-check.socket, which only
//! root reaches (`beize-login-auth`): the program that talks to the screen
//! never gets at the disk, and the one that reads the disk talks to nobody
//! else. It only checks, as the emergency gate does; nothing is opened.
//!
//! The key comes on stdin until its end; the answer on stdout is `yes`,
//! `no`, or `failed` with why in the journal.

use std::io::{Read, Write};
use std::path::Path;
use std::thread;

use crate::emergency::{ROOT_LUKS, WRONG_KEY_DELAY, normalized};
use crate::luks;

/// More than any key: PAM's longest answer.
const LONGEST: u64 = 512;

pub fn run() -> Result<(), String> {
    let mut typed = String::new();
    std::io::stdin()
        .take(LONGEST)
        .read_to_string(&mut typed)
        .map_err(|e| format!("reading the key: {e}"))?;
    let checked = luks::opens(Path::new(ROOT_LUKS), &normalized(&typed));
    let (says, result) = match checked {
        Ok(true) => ("yes", Ok(())),
        Ok(false) => {
            eprintln!("beize-tpm: a wrong recovery key");
            thread::sleep(WRONG_KEY_DELAY);
            ("no", Ok(()))
        }
        Err(e) => ("failed", Err(e)),
    };
    std::io::stdout()
        .write_all(says.as_bytes())
        .map_err(|e| format!("answering: {e}"))?;
    result
}
