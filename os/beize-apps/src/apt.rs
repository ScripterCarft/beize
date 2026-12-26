//! A vendor's APT repository, as far as Beize reads it: the signed list of
//! its files (`InRelease`), in it the checksum of the list of packages, in
//! that the package with its own. Read only by `beize-app-unpack`, which has
//! neither network nor rights.

use crate::recipe::Apt;
use crate::{MAX_PACKAGE, valid_path, valid_sha256, version};

/// The newest package of a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub version: String,
    /// Below the repository's root.
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// Where the signed list and the list of packages lie, below the root.
pub fn release(apt: &Apt) -> String {
    format!("dists/{}/InRelease", apt.suite)
}

pub fn packages(apt: &Apt) -> String {
    format!("dists/{}/{}", apt.suite, listed(apt))
}

/// The list of packages as the signed list names it.
fn listed(apt: &Apt) -> String {
    format!("{}/binary-amd64/Packages", apt.component)
}

/// The list of packages' checksum in the signed list, which must be for this
/// suite: a vendor's key signs others too.
pub fn packages_sha256(release: &str, apt: &Apt) -> Result<String, String> {
    let field = |name: &str| {
        release
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .map(str::trim)
    };
    if field("Suite") != Some(&apt.suite) && field("Codename") != Some(&apt.suite) {
        return Err(format!("the signed list is not for {:?}", apt.suite));
    }
    let name = listed(apt);
    release
        .lines()
        .skip_while(|line| line.trim_end() != "SHA256:")
        .skip(1)
        .take_while(|line| line.starts_with(' '))
        .find_map(|line| {
            let mut words = line.split_whitespace();
            let (sum, _size, path) = (words.next()?, words.next()?, words.next()?);
            (path == name && valid_sha256(sum)).then(|| sum.to_owned())
        })
        .ok_or_else(|| format!("the signed list has no {name}"))
}

/// The newest package of the recipe's name.
pub fn newest(packages: &str, apt: &Apt) -> Result<Package, String> {
    let mut newest: Option<Package> = None;
    for entry in packages.split("\n\n") {
        let field = |name: &str| {
            entry
                .lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
                .map(str::trim)
        };
        if field("Package") != Some(&apt.package) || field("Architecture") != Some("amd64") {
            continue;
        }
        let package = package(field).ok_or_else(|| format!("an odd entry of {}", apt.package))?;
        if newest
            .as_ref()
            .is_none_or(|n| version::newer(&package.version, &n.version))
        {
            newest = Some(package);
        }
    }
    newest.ok_or_else(|| format!("the vendor lists no {}", apt.package))
}

fn package<'a>(field: impl Fn(&str) -> Option<&'a str>) -> Option<Package> {
    Some(Package {
        version: field("Version").filter(|v| version::valid(v))?.to_owned(),
        path: field("Filename").filter(|p| valid_path(p))?.to_owned(),
        size: field("Size")?
            .parse()
            .ok()
            .filter(|s| (1..=MAX_PACKAGE).contains(s))?,
        sha256: field("SHA256").filter(|s| valid_sha256(s))?.to_owned(),
    })
}

/// What a vendor's lists may say. For the fuzzer (fuzz/) and its regression
/// test; panics only on a bug.
#[doc(hidden)]
pub fn fuzz_lists(bytes: &[u8]) {
    let apt = Apt {
        url: "https://example.org".into(),
        suite: "stable".into(),
        component: "main".into(),
        package: "test-app".into(),
        key: "app.gpg".into(),
    };
    let text = String::from_utf8_lossy(bytes);
    let _ = packages_sha256(&text, &apt);
    if let Ok(package) = newest(&text, &apt) {
        assert!(valid_path(&package.path) && version::valid(&package.version));
        assert!(!version::newer(&package.version, &package.version));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every input the fuzzer keeps runs on every test, without a fuzzer.
    #[test]
    fn fuzz_inputs_still_pass() {
        let fuzz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
        let mut inputs = 0;
        for dir in ["corpus/apps_list", "regressions/apps_list"] {
            for entry in std::fs::read_dir(fuzz.join(dir)).into_iter().flatten() {
                fuzz_lists(&std::fs::read(entry.unwrap().path()).unwrap());
                inputs += 1;
            }
        }
        assert!(inputs > 0);
    }

    fn apt() -> Apt {
        Apt {
            url: "https://example.org".into(),
            suite: "stable".into(),
            component: "main".into(),
            package: "app".into(),
            key: "app.gpg".into(),
        }
    }

    fn sum(digit: &str) -> String {
        digit.repeat(64)
    }

    fn entry(name: &str, version: &str, digit: &str) -> String {
        format!(
            "Package: {name}\nArchitecture: amd64\nVersion: {version}\nDepends: x\n\
             Filename: pool/{name}_{version}.deb\nSize: 5\nSHA256: {}\nDescription: a\n b\n",
            sum(digit)
        )
    }

    #[test]
    fn the_checksum_is_the_sha256_of_this_list() {
        let (md5, right, other) = (sum("1"), sum("2"), sum("3"));
        let release = format!(
            "Origin: X\nSuite: stable\nMD5Sum:\n {md5} 9 main/binary-amd64/Packages\nSHA256:\n \
             {other} 9 main/binary-arm64/Packages\n {right} 9 main/binary-amd64/Packages\n"
        );
        assert_eq!(packages_sha256(&release, &apt()), Ok(right));
        let mut nightly = apt();
        nightly.suite = "nightly".into();
        assert!(packages_sha256(&release, &nightly).is_err());
        assert!(packages_sha256("Suite: stable\nSHA256:\n", &apt()).is_err());
        assert!(packages_sha256("", &apt()).is_err());
    }

    #[test]
    fn the_newest_version_counts_not_the_last() {
        let list = [
            entry("app", "1.9", "a"),
            entry("app", "1.10", "b"),
            entry("app", "1.2", "c"),
            entry("app-beta", "9.0", "d"),
        ]
        .join("\n");
        let found = newest(&list, &apt()).unwrap();
        assert_eq!((found.version.as_str(), found.sha256), ("1.10", sum("b")));
        assert_eq!(found.path, "pool/app_1.10.deb");
        assert!(newest(&entry("other", "1", "a"), &apt()).is_err());
    }

    #[test]
    fn an_entry_that_leads_elsewhere_is_refused() {
        let good = entry("app", "1.0", "a");
        for (from, to) in [
            ("pool/app", "../../app"),
            ("pool/app", "/etc/app"),
            ("Version: 1.0", "Version: ../1.0"),
            ("Size: 5", "Size: 0"),
            ("Size: 5", "Size: 99999999999999"),
            ("SHA256: a", "SHA256: /"),
        ] {
            assert!(good.contains(from));
            assert!(newest(&good.replace(from, to), &apt()).is_err(), "{to}");
        }
    }
}
