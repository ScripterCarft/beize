//! Which Vulkan drivers a program loads. The loader opens every driver
//! installed for each instance, lavapipe among them, which brings LLVM:
//! 1.7 MB of memory for each program and 6 ms of its start, 90 ms the first
//! time (22.12.), on a computer whose GPU draws. As Chromium takes
//! SwiftShader only where the GPU fails, Beize asks the GPUs' drivers first.

use std::sync::Mutex;

/// The loader's own switch (`docs/LoaderDriverInterface.md`): patterns of
/// the names of the drivers' files.
const DISABLE: &str = "VK_LOADER_DRIVERS_DISABLE";
/// Mesa's `lvp_icd.x86_64.json`.
const LAVAPIPE: &str = "*lvp*";

/// `create`, which makes a Vulkan instance, without lavapipe. The caller
/// makes one with every driver if that finds no GPU to draw with.
pub fn without_lavapipe<T>(create: impl FnOnce() -> T) -> T {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    let before = std::env::var_os(DISABLE);
    let value = match &before {
        Some(set) => {
            let mut all = set.clone();
            all.push(",");
            all.push(LAVAPIPE);
            all
        }
        None => LAVAPIPE.into(),
    };
    // SAFETY: another thread may read the environment meanwhile: glibc's
    // getenv is written for a setenv and unsetenv beside it (2.44,
    // stdlib/getenv.c), and those take a lock, as Rust's.
    unsafe { std::env::set_var(DISABLE, value) };
    let made = create();
    // Not for the programs this one starts: a terminal's shell.
    // SAFETY: as above.
    unsafe {
        match before {
            Some(before) => std::env::set_var(DISABLE, before),
            None => std::env::remove_var(DISABLE),
        }
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lavapipe_is_out_only_meanwhile() {
        let seen = || std::env::var(DISABLE).ok();
        assert_eq!(without_lavapipe(seen).as_deref(), Some(LAVAPIPE));
        // The programs started later, a terminal's shell, see nothing.
        assert_eq!(seen(), None);
        // What the owner set stays.
        // SAFETY: no other test of this crate reads the environment.
        unsafe { std::env::set_var(DISABLE, "*other*") };
        assert_eq!(without_lavapipe(seen).as_deref(), Some("*other*,*lvp*"));
        assert_eq!(seen().as_deref(), Some("*other*"));
    }
}
