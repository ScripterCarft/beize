//! What holds for how every scenario is written, read from their sources: a
//! mistake here is known in `bz check`, not by chance in a VM.

use std::fs;
use std::path::Path;

/// The scenarios' files: where they are, and their text.
pub(super) fn all() -> Vec<(String, String)> {
    let files = of_kind("rs");
    assert!(files.len() > 10, "only {} files read", files.len());
    files
}

/// The scripts they bring into a machine, likewise.
pub(super) fn scripts() -> Vec<(String, String)> {
    let files = of_kind("sh");
    assert!(!files.is_empty(), "no script read");
    files
}

fn of_kind(kind: &str) -> Vec<(String, String)> {
    fn read(dir: &Path, kind: &str, into: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                read(&path, kind, into);
            } else if path.extension().is_some_and(|e| e == kind) {
                into.push((
                    path.display().to_string(),
                    fs::read_to_string(&path).unwrap(),
                ));
            }
        }
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/vm/smoke");
    let mut files = Vec::new();
    read(&dir, kind, &mut files);
    files
}

/// The string literals of Rust's `text`, as the program has them, each with
/// the line it begins in.
fn literals(text: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut line = 1;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => line += 1,
            '/' if chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            // The character `"`, or `\"`.
            '\'' => {
                chars.next_if_eq(&'\\');
                if chars.next_if_eq(&'"').is_some() {
                    chars.next_if_eq(&'\'');
                }
            }
            '"' => {
                let begins = line;
                let mut literal = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            // Goes on after the next line's indent.
                            Some('\n') => {
                                line += 1;
                                while let Some(c) = chars.next_if(|c| c.is_whitespace()) {
                                    line += usize::from(c == '\n');
                                }
                            }
                            Some(escaped) => literal.push(escaped),
                            None => {}
                        },
                        c => {
                            line += usize::from(c == '\n');
                            literal.push(c);
                        }
                    }
                }
                found.push((begins, literal));
            }
            _ => {}
        }
    }
    found
}

/// Whether a step of the guest's `command` is a pipe that ends in a grep
/// which prints: with nothing to print, it fails the whole command.
fn fails_with_nothing_found(command: &str) -> bool {
    // Without what is quoted or in brackets: other shells, conditions, and
    // what only gives its words.
    let (mut outer, mut quote, mut depth) = (String::new(), None, 0usize);
    for c in command.chars() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(' | '{') => depth += 1,
            (None, ')' | '}') => depth = depth.saturating_sub(1),
            (None, c) if depth == 0 => outer.push(c),
            (None, _) => {}
        }
    }
    outer.split(';').any(|step| {
        let Some((_, last)) = step.rsplit_once(" | ") else {
            return false;
        };
        let mut words = last.split_whitespace();
        words.next() == Some("grep")
            && !last.contains("&&")
            && !last.contains("||")
            && !words.any(|w| w.starts_with('-') && w.contains('q'))
    })
}

#[test]
fn a_query_that_finds_nothing_is_answered() {
    let found: Vec<String> = all()
        .iter()
        .filter(|(path, _)| !path.ends_with("sources.rs"))
        .flat_map(|(path, text)| {
            literals(text)
                .into_iter()
                .filter(|(_, literal)| fails_with_nothing_found(literal))
                .map(move |(line, _)| format!("{path}:{line}"))
        })
        .collect();
    assert!(
        found.is_empty(),
        "nothing there yet is an answer: `| found` instead of `| grep` (vm/debug.rs), and the \
         test says itself what it misses, in {found:#?}"
    );
}

#[test]
fn which_queries_fail_with_nothing_found() {
    for command in [
        "journalctl -o cat | grep '^key '",
        "a; journalctl | grep -c '^a; b | c'; systemctl stop x",
        "{SAID} | grep -E '(a|b)'",
    ] {
        assert!(fails_with_nothing_found(command), "{command}");
    }
    for command in [
        "journalctl | found '^key '",
        "journalctl | grep '^key ' || true",
        "journalctl | grep '^key ' | tail -n 1",
        "journalctl | grep -q '^key ' && break",
        "echo N-$(journalctl | grep -c x)",
        "n() { journalctl | grep -c x; }; n",
        "run0 sh -c 'journalctl | grep x; true'",
    ] {
        assert!(!fails_with_nothing_found(command), "{command}");
    }
}

#[test]
fn literals_are_read_as_rust_reads_them() {
    let text =
        "// no \"one\"\nlet a = '\"';\nf(\"b \\\"c\\\" \\\n    d\");\nlet e: &'static str = \"f\";";
    assert_eq!(
        literals(text),
        [(3, "b \"c\" d".to_owned()), (5, "f".to_owned())]
    );
}
