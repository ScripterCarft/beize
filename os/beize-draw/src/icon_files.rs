//! An icon as a theme has it: one picture in files of several sizes. The
//! file is chosen where the pixels are known – when a scene is rasterized
//! at the screen's scale (`Scene::quads`, ADR 0034 §5) –, as the Icon Theme
//! Specification looks an icon up by its size and scale: a 56-point icon on
//! a screen of scale 1.5 is drawn from the file for 84 pixels.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One icon's files, each with the pixels it is made for, None for a
/// scalable one (SVG); in the order that wins a tie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconFiles(Arc<[(Option<u32>, PathBuf)]>);

impl IconFiles {
    /// The files of one icon, those that win a tie first; None for none.
    pub fn new(files: Vec<(Option<u32>, PathBuf)>) -> Option<IconFiles> {
        (!files.is_empty()).then(|| IconFiles(files.into()))
    }

    /// A single file, drawn at any size.
    pub fn one(path: PathBuf) -> IconFiles {
        IconFiles(Arc::from([(None, path)]))
    }

    /// The file to draw `pixels` from: the one of that size, then a
    /// scalable one, then the nearest larger, then the nearest smaller –
    /// scaled down rather than up (the specification's `LookupIcon`, with
    /// a scalable file preferred to scaling a bitmap); on a tie the
    /// earlier.
    pub fn file(&self, pixels: u32) -> Option<&Path> {
        let rank = |made: Option<u32>| match made {
            Some(p) if p == pixels => (0, 0),
            None => (1, 0),
            Some(p) if p > pixels => (2, p - pixels),
            Some(p) => (3, pixels - p),
        };
        // `min_by_key` keeps the first of equals.
        self.0
            .iter()
            .min_by_key(|(made, _)| rank(*made))
            .map(|(_, path)| path.as_path())
    }
}

/// For the log: each file with its size.
impl fmt::Display for IconFiles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (made, path)) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            match made {
                Some(p) => write!(f, "{} ({p} px)", path.display())?,
                None => write!(f, "{} (any size)", path.display())?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_wins_then_scalable_then_larger_then_smaller() {
        let files = |sizes: &[Option<u32>]| {
            let files = sizes
                .iter()
                .enumerate()
                .map(|(i, s)| (*s, PathBuf::from(i.to_string())))
                .collect();
            IconFiles::new(files).expect("files")
        };
        let chosen = |icon: &IconFiles, pixels| icon.file(pixels).map(|p| p.display().to_string());
        let icon = files(&[Some(32), Some(64), None, Some(48), Some(96)]);
        assert_eq!(chosen(&icon, 48).as_deref(), Some("3"));
        // At scale 1.5 the 56-point icon is 84 pixels: no file of that
        // size, the scalable one.
        assert_eq!(chosen(&icon, 84).as_deref(), Some("2"));
        let bitmaps = files(&[Some(32), Some(64), Some(128)]);
        assert_eq!(chosen(&bitmaps, 56).as_deref(), Some("1"));
        assert_eq!(chosen(&bitmaps, 84).as_deref(), Some("2"));
        assert_eq!(chosen(&bitmaps, 256).as_deref(), Some("2"));
        assert_eq!(chosen(&bitmaps, 16).as_deref(), Some("0"));
        // A tie: the earlier.
        let tie = files(&[Some(48), Some(48)]);
        assert_eq!(chosen(&tie, 48).as_deref(), Some("0"));
        assert_eq!(IconFiles::new(Vec::new()), None);
    }
}
