//! Booting the disk image in QEMU: interactively (`bz run`) and as the
//! automated end-to-end test (`bz smoke`).

mod checks;
mod console;
mod debug;
mod machine;
mod report;
mod run;
mod serve;
mod smoke;

pub use console::trace;
pub use debug::debug;
pub use run::run;
#[cfg(test)]
pub use smoke::Red;
pub use smoke::{
    DesktopPart, RedScenarios, Share, Slow, short, slower, slower_whole, smoke, tested,
};
