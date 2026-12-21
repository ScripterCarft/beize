//! The accounts the greeter offers: the persons' (`beize_login::is_person`),
//! from NSS as `getent passwd` lists them – userdb's too (ADR 0021).

use std::ffi::CStr;

pub struct Account {
    /// The login name, which PAM gets.
    pub name: String,
    /// What the screen shows: the full name (GECOS' first field), else the
    /// login name.
    pub shown: String,
}

/// The persons' accounts, by uid.
pub fn persons() -> Vec<Account> {
    let mut found = Vec::new();
    // SAFETY: setpwent/getpwent_r/endpwent from this one thread; `entry`
    // is plain data that getpwent_r fills, its strings in `buffer`, read
    // before the next call.
    unsafe {
        libc::setpwent();
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut buffer = vec![0 as libc::c_char; 16 * 1024];
        loop {
            let mut result = std::ptr::null_mut();
            let r = libc::getpwent_r(&mut entry, buffer.as_mut_ptr(), buffer.len(), &mut result);
            if r != 0 || result.is_null() {
                break;
            }
            let uid = entry.pw_uid;
            if !(beize_login::FIRST_PERSON_UID..=beize_login::LAST_PERSON_UID).contains(&uid) {
                continue;
            }
            let name = CStr::from_ptr(entry.pw_name).to_string_lossy().into_owned();
            let gecos = if entry.pw_gecos.is_null() {
                String::new()
            } else {
                CStr::from_ptr(entry.pw_gecos)
                    .to_string_lossy()
                    .into_owned()
            };
            found.push((uid, account(name, &gecos)));
        }
        libc::endpwent();
    }
    found.sort_by_key(|(uid, _)| *uid);
    found.dedup_by_key(|(uid, _)| *uid);
    found.into_iter().map(|(_, account)| account).collect()
}

/// The account this runs as: the one the lock screen unlocks.
pub fn own() -> Vec<Account> {
    // SAFETY: getuid always succeeds.
    let name = beize_login::name_of(unsafe { libc::getuid() });
    let mut own = persons();
    own.retain(|account| Some(&account.name) == name.as_ref());
    own
}

fn account(name: String, gecos: &str) -> Account {
    let full = gecos.split(',').next().unwrap_or("").trim();
    let shown = if full.is_empty() {
        name.clone()
    } else {
        full.to_owned()
    };
    Account { name, shown }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_full_name_if_there_is_one() {
        assert_eq!(account("joe".into(), "Joe S,,,").shown, "Joe S");
        assert_eq!(account("joe".into(), "").shown, "joe");
        assert_eq!(account("joe".into(), " ,room").shown, "joe");
    }
}
