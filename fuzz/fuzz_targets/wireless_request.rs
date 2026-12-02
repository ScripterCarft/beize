//! What an unprivileged caller sends beize-wirelessd before polkit is asked:
//! Varlink messages and the calls in them (sd-json).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| beize_wireless::fuzz_request(data));
