//! A vendor's lists as beize-app-unpack reads them (after their signature is
//! checked, but parsed strictly all the same).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| beize_apps::apt::fuzz_lists(data));
