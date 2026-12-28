//! What shows files (ADR 0039 §4): the places at the side (`Sidebar`) and
//! what a folder holds, as a list or as pictures (`View`). The file dialog
//! is made of them, and Sift will be. They know no file system: whoever
//! uses them reads the folders and says what each row shows.

mod sidebar;
mod view;

use std::path::PathBuf;
use std::sync::Arc;

use beize_draw::{IconFiles, Photo};

pub use sidebar::{Place, Section, Sidebar, WIDTH as SIDEBAR_WIDTH};
pub use view::{Item, Mode, View};

/// A folder's picture (recipes/fluent-emoji.toml).
const FOLDER: &str = "/usr/share/beize/images/folder.png";

/// A folder's picture, for a button that names one.
pub fn folder() -> IconFiles {
    IconFiles::one(PathBuf::from(FOLDER))
}

/// What stands before a name.
#[derive(Clone)]
pub enum Picture {
    Folder,
    /// A symbol for what the file is (`Scene::symbol`).
    Symbol(&'static str),
    /// Its picture among pictures, `Symbol` in a list.
    Photo(&'static str, Arc<Photo>),
}

/// What an input did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// It looks different: draw again.
    Changed,
    /// Something else is chosen.
    Chosen,
    /// This one is to be opened: a double click.
    Opened(usize),
}
