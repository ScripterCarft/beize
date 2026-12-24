//! A block list as beize-updated reads it from the fetcher's cache, unsigned,
//! and a request's ranges.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| beize_update::blocks::fuzz_blocks(data));
