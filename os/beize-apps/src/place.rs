//! Where an app of a person's keeps what is its own: its data in their home,
//! and its runtime directory, which holds the two sockets that reach into
//! its sandbox. `beize-app` makes them as the person, `beize-appsd` puts them
//! into the sandbox as its home and `$XDG_RUNTIME_DIR`, `beize-app-init`
//! checks there that both are the person's.
//!
//! The app can write in both. So nothing outside the sandbox takes a path in
//! them for what it was: the runtime directory is made anew for each sandbox,
//! and what only `beize-app` needs lies beside it.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The app's connection to the compositor (`wp_security_context_v1`), in its
/// runtime directory: what it knows as `$WAYLAND_DISPLAY`.
pub const WAYLAND: &str = "wayland-0";
/// Where `beize-app-init` hears what to start: a [`Launch`] per connection,
/// answered with one byte, 1 if it started. The sandbox ends the app when the
/// first of them closes.
pub const START: &str = "beize-start";
/// The app's data, below the person's home.
pub fn data(home: &Path, id: &str) -> PathBuf {
    home.join(".local/share/beize-apps").join(id)
}

/// The app's runtime directory, below the person's.
pub fn runtime(runtime: &Path, id: &str) -> PathBuf {
    runtime.join("beize-apps").join(id)
}

/// Held while `beize-app` starts the sandbox: two starts at once make one.
pub fn lock(runtime: &Path, id: &str) -> PathBuf {
    runtime.join("beize-apps").join(format!("{id}.lock"))
}

/// The most a start may say: addresses to open, no documents.
pub const MAX_LAUNCH: usize = 256 * 1024;

/// One start of the app, the first or another while it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// The desktop is dark.
    pub dark: bool,
    /// The activation token its window shows with; empty for none.
    pub token: String,
    pub args: Vec<String>,
}

impl Launch {
    /// Its length, then `dark` or `light`, the token and the arguments, each
    /// ended by a NUL: none of them can hold one.
    pub fn write(&self, to: &mut impl Write) -> io::Result<()> {
        let bytes = self.to_bytes();
        if bytes.len() > MAX_LAUNCH {
            return Err(io::Error::other("too much to open at once"));
        }
        let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
        to.write_all(&length.to_le_bytes())?;
        to.write_all(&bytes)
    }

    pub fn read(from: &mut impl Read) -> io::Result<Launch> {
        let mut length = [0; 4];
        from.read_exact(&mut length)?;
        let length = usize::try_from(u32::from_le_bytes(length)).map_err(io::Error::other)?;
        if length > MAX_LAUNCH {
            return Err(io::Error::other("too much to open at once"));
        }
        let mut bytes = vec![0; length];
        from.read_exact(&mut bytes)?;
        Launch::parse(&bytes).ok_or_else(|| io::Error::other("nothing a start says"))
    }

    fn to_bytes(&self) -> Vec<u8> {
        let look = if self.dark { "dark" } else { "light" };
        let mut bytes = Vec::new();
        for text in [look, &self.token]
            .into_iter()
            .chain(self.args.iter().map(String::as_str))
        {
            bytes.extend(text.bytes().filter(|b| *b != 0));
            bytes.push(0);
        }
        bytes
    }

    fn parse(bytes: &[u8]) -> Option<Launch> {
        let mut texts = std::str::from_utf8(bytes)
            .ok()?
            .strip_suffix('\0')?
            .split('\0');
        let dark = match texts.next()? {
            "dark" => true,
            "light" => false,
            _ => return None,
        };
        Some(Launch {
            dark,
            token: texts.next()?.to_owned(),
            args: texts.map(str::to_owned).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_arrives_as_it_was_sent() {
        for launch in [
            Launch::default(),
            Launch {
                dark: true,
                token: "t-1".into(),
                args: vec!["https://example.org/ä b".into(), String::new()],
            },
        ] {
            let mut sent = Vec::new();
            launch.write(&mut sent).unwrap();
            assert_eq!(Launch::read(&mut sent.as_slice()).unwrap(), launch);
            sent.pop();
            assert!(Launch::read(&mut sent.as_slice()).is_err());
        }
        assert!(Launch::read(&mut [255u8; 8].as_slice()).is_err());
        // Nothing of ours.
        for odd in [&b""[..], b"dark", b"dark\0", b"grey\0\0", b"dark\0\xff\0"] {
            assert_eq!(Launch::parse(odd), None);
        }
    }
}
