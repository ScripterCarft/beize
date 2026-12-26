//! Takes over what `beize-app-unpack` unpacked: a copy that belongs to root,
//! read by all, written by nobody. A copy, not the tree itself: whoever could
//! write that one cannot write this. The tree belongs to a process that read
//! what strangers wrote, so it is walked by descriptors that follow no link;
//! only directories, files and links come along, no owner, no setuid bit.

use std::ffi::CStr;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use rustix::fs::{self as at, AtFlags, CWD, Dir, FileType, Mode, OFlags};

/// Deeper than any app's files.
const DEPTH: u32 = 64;
const READ_DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// Copies the directory `files` below `from` to `to`, which is made.
pub fn tree(from: &Path, files: &str, to: &Path) -> io::Result<()> {
    let mut source = at::openat(CWD, from, READ_DIR, Mode::empty())?;
    for part in files.split('/') {
        source = at::openat(&source, part, READ_DIR, Mode::empty())?;
    }
    at::mkdirat(CWD, to, Mode::from_raw_mode(0o755))?;
    let target = at::openat(CWD, to, READ_DIR, Mode::empty())?;
    copy(&source, &target, DEPTH)?;
    // On the disk before anything starts from it.
    at::syncfs(&target)?;
    Ok(())
}

fn copy(from: &OwnedFd, to: &OwnedFd, depth: u32) -> io::Result<()> {
    if depth == 0 {
        return Err(io::Error::other("the app's directories are too deep"));
    }
    for entry in Dir::read_from(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        one(from, to, name, depth)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", name.to_string_lossy())))?;
    }
    Ok(())
}

fn one(from: &OwnedFd, to: &OwnedFd, name: &CStr, depth: u32) -> io::Result<()> {
    let found = at::statat(from, name, AtFlags::SYMLINK_NOFOLLOW)?;
    match FileType::from_raw_mode(found.st_mode) {
        FileType::Directory => {
            let source = at::openat(from, name, READ_DIR, Mode::empty())?;
            at::mkdirat(to, name, Mode::from_raw_mode(0o755))?;
            let target = at::openat(to, name, READ_DIR, Mode::empty())?;
            copy(&source, &target, depth - 1)
        }
        FileType::RegularFile => {
            // Not a pipe put there meanwhile, which would hold the open up.
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let source = at::openat(from, name, flags, Mode::empty())?;
            let found = at::fstat(&source)?;
            if FileType::from_raw_mode(found.st_mode) != FileType::RegularFile {
                return Err(io::Error::other("changed while it was read"));
            }
            let runs = found.st_mode & 0o111 != 0;
            let mode = Mode::from_raw_mode(if runs { 0o755 } else { 0o644 });
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
            let target = at::openat(to.as_fd(), name, flags, mode)?;
            io::copy(&mut File::from(source), &mut File::from(target))?;
            Ok(())
        }
        // Followed only by the app, in its sandbox.
        FileType::Symlink => {
            let target = at::readlinkat(from, name, Vec::new())?;
            Ok(at::symlinkat(target.as_c_str(), to, name)?)
        }
        _ => Err(io::Error::other(
            "neither a file nor a directory nor a link",
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("beize-take-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("from/opt/app/bin")).unwrap();
        dir
    }

    #[test]
    fn a_copy_has_the_files_and_no_rights_of_theirs() {
        let dir = scratch("copy");
        let app = dir.join("from/opt/app");
        fs::write(app.join("bin/run"), "x").unwrap();
        fs::set_permissions(app.join("bin/run"), fs::Permissions::from_mode(0o6775)).unwrap();
        fs::write(app.join("data"), "secret?").unwrap();
        fs::set_permissions(app.join("data"), fs::Permissions::from_mode(0o666)).unwrap();
        symlink("/etc/shadow", app.join("link")).unwrap();
        fs::write(dir.join("from/other"), "not wanted").unwrap();
        tree(&dir.join("from"), "opt/app", &dir.join("to")).unwrap();
        let mode = |p: &str| fs::metadata(dir.join("to").join(p)).unwrap().mode_bits();
        assert_eq!((mode("bin/run"), mode("data")), (0o755, 0o644));
        assert_eq!(fs::read(dir.join("to/data")).unwrap(), b"secret?");
        // The link is a link, not what it leads to.
        assert_eq!(
            fs::read_link(dir.join("to/link")).unwrap(),
            Path::new("/etc/shadow")
        );
        assert_eq!(fs::read_dir(dir.join("to")).unwrap().count(), 3);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_link_in_the_way_and_a_pipe_are_refused() {
        let dir = scratch("odd");
        // The app's directory itself a link to somewhere else.
        symlink("/etc", dir.join("from/opt/evil")).unwrap();
        assert!(tree(&dir.join("from"), "opt/evil", &dir.join("evil")).is_err());
        let pipe = dir.join("from/opt/app/pipe");
        // Not `mkfifo`: started beside another test, it would hold that one's
        // lock for a moment.
        at::mknodat(CWD, &pipe, FileType::Fifo, Mode::from_raw_mode(0o600), 0).unwrap();
        assert!(tree(&dir.join("from"), "opt/app", &dir.join("to")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    trait Bits {
        fn mode_bits(&self) -> u32;
    }

    impl Bits for fs::Metadata {
        fn mode_bits(&self) -> u32 {
            self.permissions().mode() & 0o7777
        }
    }
}
