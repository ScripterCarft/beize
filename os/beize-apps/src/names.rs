//! What a person types for an app: its id, or as much of it as says which one
//! (`brave` for `brave-origin`). And what the shell offers with Tab.

use std::path::Path;

/// The ids of the files in `dir` that end in `ending`: the catalog's recipes,
/// or the installed apps' desktop files.
pub fn ids(dir: &Path, ending: &str) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(ending)?.to_owned()))
        .collect();
    ids.sort();
    ids
}

/// The one app `typed` can mean: its id, or the beginning of it or of a word
/// in it, if of no other's.
pub fn meant<'a>(typed: &str, ids: &'a [String]) -> Option<&'a str> {
    let typed = typed.to_lowercase();
    if typed.is_empty() {
        return None;
    }
    if let Some(id) = ids.iter().find(|id| **id == typed) {
        return Some(id);
    }
    let begins = |id: &str| {
        id.starts_with(&typed) || id.split('-').any(|word| word.starts_with(typed.as_str()))
    };
    let mut fits = ids.iter().filter(|id| begins(id));
    match (fits.next(), fits.next()) {
        (Some(id), None) => Some(id),
        _ => None,
    }
}

/// The app whose id, or a word of it, is a slip or two away from `typed`.
pub fn nearest<'a>(typed: &str, ids: &'a [String]) -> Option<&'a str> {
    let typed = typed.to_lowercase();
    let slips = typed.chars().count().min(6) / 3;
    ids.iter()
        .map(|id| {
            let near = |word| distance(&typed, word);
            (id.split('-').map(near).fold(near(id), usize::min), id)
        })
        .filter(|(distance, _)| *distance <= slips)
        .min()
        .map(|(_, id)| id.as_str())
}

/// Letters put in, left out, changed or swapped with the next.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows: Vec<Vec<usize>> = vec![(0..=b.len()).collect()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let changed = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut least = changed.min(rows[i - 1][j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

const COMMANDS: [&str; 7] = [
    "info", "install", "list", "remove", "rollback", "run", "update",
];

/// What `word` can become after `before`, the word in front of it.
pub fn offers<'a>(
    word: &str,
    before: &str,
    catalog: &'a [String],
    installed: &'a [String],
) -> Vec<&'a str> {
    let all: Vec<&str> = match before {
        "info" => catalog.iter().map(String::as_str).collect(),
        "install" => catalog
            .iter()
            .filter(|id| !installed.contains(id))
            .map(String::as_str)
            .collect(),
        "remove" | "rollback" | "run" | "update" => installed.iter().map(String::as_str).collect(),
        "beize-app" => COMMANDS.to_vec(),
        _ => Vec::new(),
    };
    all.into_iter().filter(|o| o.starts_with(word)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> Vec<String> {
        ["1password", "brave-origin", "bruno", "jetbrains-toolbox"]
            .map(str::to_owned)
            .to_vec()
    }

    #[test]
    fn as_much_as_says_which_one_is_enough() {
        let apps = apps();
        for (typed, id) in [
            ("brave-origin", "brave-origin"),
            ("brave", "brave-origin"),
            ("Origin", "brave-origin"),
            ("toolbox", "jetbrains-toolbox"),
            ("1p", "1password"),
        ] {
            assert_eq!(meant(typed, &apps), Some(id), "{typed}");
        }
        for typed in ["br", "", "rave", "brave-origin-2", "../bruno"] {
            assert_eq!(meant(typed, &apps), None, "{typed}");
        }
        // A whole id is that app, also where another begins with it.
        let two = ["brave".to_owned(), "brave-origin".to_owned()];
        assert_eq!(meant("brave", &two), Some("brave"));
    }

    #[test]
    fn a_slip_finds_the_nearest() {
        let apps = apps();
        for (typed, id) in [
            ("bruon", "bruno"),
            ("barve", "brave-origin"),
            ("1pasword", "1password"),
            ("toolbx", "jetbrains-toolbox"),
        ] {
            assert_eq!(nearest(typed, &apps), Some(id), "{typed}");
        }
        for typed in ["", "x", "firefox", "../../etc/passwd"] {
            assert_eq!(nearest(typed, &apps), None, "{typed}");
        }
    }

    #[test]
    fn tab_offers_what_can_follow() {
        let (all, here) = (apps(), vec!["bruno".to_owned()]);
        assert_eq!(
            offers("r", "beize-app", &all, &here),
            ["remove", "rollback", "run"]
        );
        assert_eq!(offers("b", "install", &all, &here), ["brave-origin"]);
        assert_eq!(offers("", "remove", &all, &here), ["bruno"]);
        assert!(offers("", "bruno", &all, &here).is_empty());
    }
}
