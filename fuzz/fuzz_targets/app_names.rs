//! A question for a name as an app sends it to beize-app-names.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| beize_apps::asked::fuzz_asked(data));
