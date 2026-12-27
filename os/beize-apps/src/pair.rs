//! 1Password and the browsers whose pages it fills in (ADR 0039 §5): the one
//! pair of apps that reach each other, each in its own sandbox, once both are
//! installed. The browser starts 1Password's helper, the helper connects to
//! 1Password, and 1Password looks at who that is: the helper's group, its
//! parent and that one's program. Nothing here answers for it; what it needs
//! for its look it is given.

/// Whose passwords.
pub const PASSWORDS: &str = "1password";
const BROWSERS: [&str; 1] = ["brave-origin"];

/// The user namespace both are in, and the unit that keeps it. The kernel lets
/// no process look into one of another user namespace, except whoever owns
/// that: this is root's. So 1Password, which has to see the processes of
/// others for its look, can open the browser's only, and nothing of the
/// person's can look into either of the two.
pub const USERS: &str = "/run/beize/app-pair";
pub const USERS_UNIT: &str = "beize-app-pair.service";

/// Puts the helper into [`HELPER`], setgid as its vendor's installer does.
pub const HELPER_UNIT: &str = "beize-app-helper.service";
/// Where it lies: a file system only root reaches.
pub const HELPER: &str = "/run/beize/helper/1Password";
/// Where the browser finds it, as its [`HOST`] says.
pub const HELPER_INSIDE: &str = "/opt/1Password";
/// What tells the browser which extensions may start the helper: a file of
/// the catalog, and where Chromium looks for it.
pub const HOST: &str = "1password.host.json";
pub const HOST_INSIDE: &str = "/etc/chromium/native-messaging-hosts/com.1password.1password.json";
/// Where 1Password listens for the helper, in its `$XDG_RUNTIME_DIR`.
pub const SOCKET: &str = "1Password-BrowserSupport.sock";

/// The apps `id` is a pair with.
pub fn partners(id: &str) -> &'static [&'static str] {
    if id == PASSWORDS {
        &BROWSERS
    } else if BROWSERS.contains(&id) {
        &[PASSWORDS]
    } else {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_is_one_from_both_sides() {
        assert_eq!(partners(PASSWORDS), BROWSERS);
        for browser in BROWSERS {
            assert_eq!(partners(browser), [PASSWORDS]);
        }
        assert!(partners("test-app").is_empty());
    }
}
