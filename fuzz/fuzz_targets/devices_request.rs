//! What an unprivileged caller sends beize-devicesd before it answers:
//! Varlink messages and the calls in them (sd-json).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| beize_devices::fuzz_request(data));
