//! `beize-app-documents` – mounts the file system in which an app finds the
//! files a person chose for it (ADR 0039 §4). xdg-document-portal, a program
//! of the person's, answers for what is in it; mounting takes root. Other
//! systems have the setuid program fusermount3 for that, which mounts
//! anything a caller names anywhere they may write. Beize has no setuid
//! programs: this one mounts for whoever connects at one place alone, `doc`
//! in their own runtime directory, and takes nothing they say.
//!
//! It answers with the file system's end (`/dev/fuse`) and stays: with the
//! connection the mount goes too, so none is left whose program ended.
//!
//! Called as `fusermount3`, which libfuse starts in the portal, it is the
//! other end of that: without any right it asks, hands the answer on as
//! libfuse waits for it, and holds the connection as long as the portal runs.

use std::ffi::OsString;
use std::io::{IoSlice, IoSliceMut, Read};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;

use beize_apps::place::{DOCUMENTS, MOUNTS};
use rustix::fs::{AtFlags, Mode, OFlags, StatxAttributes, StatxFlags, open, openat, statx};
use rustix::io::Errno;
use rustix::mount::{
    FsMountFlags, FsOpenFlags, MountAttrFlags, MoveMountFlags, UnmountFlags, fsconfig_create,
    fsconfig_set_fd, fsconfig_set_flag, fsconfig_set_string, fsmount, fsopen, move_mount, unmount,
};
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args
        .first()
        .is_some_and(|called| Path::new(called).file_name() == Some("fusermount3".as_ref()))
    {
        return match ask(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => failed(&format!("fusermount3: {e}")),
        };
    }
    let stream = match std::io::stdin().as_fd().try_clone_to_owned() {
        Ok(fd) => UnixStream::from(fd),
        Err(e) => return failed(&e.to_string()),
    };
    match serve(stream) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => failed(&e),
    }
}

/// `fusermount3 -o <options> -- <where>`. The options are the portal's own
/// and what the server sets; unmounting is the server's, by itself.
fn ask(args: &[OsString]) -> Result<(), String> {
    if args.iter().any(|a| a == "-u" || a == "--unmount") {
        return Ok(());
    }
    let own = std::env::var_os("XDG_RUNTIME_DIR").map(|dir| Path::new(&dir).join(DOCUMENTS));
    if own.is_none() || args.last().map(Path::new) != own.as_deref() {
        return Err("Beize mounts only the documents of the portal".into());
    }
    let waits = std::env::var("_FUSE_COMMFD")
        .ok()
        .and_then(|fd| fd.parse::<RawFd>().ok())
        .filter(|fd| *fd > 2)
        .ok_or("nobody waits for the mount")?;
    // SAFETY: libfuse opened it for this process and says so; nothing else
    // here has it.
    let mut waits = UnixStream::from(unsafe { OwnedFd::from_raw_fd(waits) });
    let server = UnixStream::connect(MOUNTS).map_err(|e| format!("{MOUNTS}: {e}"))?;
    let device = receive(&server).map_err(|e| format!("{MOUNTS}: {e}"))?;
    let device = device.ok_or("it was not mounted; the journal says why")?;
    send(&waits, device.as_fd()).map_err(|e| format!("answering: {e}"))?;
    drop(device);
    // Until the portal ends.
    let _ = waits.read(&mut [0]);
    drop(server);
    Ok(())
}

fn receive(server: &UnixStream) -> rustix::io::Result<Option<OwnedFd>> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut said = [0];
    recvmsg(
        server,
        &mut [IoSliceMut::new(&mut said)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC,
    )?;
    Ok(control.drain().find_map(|message| match message {
        RecvAncillaryMessage::ScmRights(mut devices) => devices.next(),
        _ => None,
    }))
}

fn failed(why: &str) -> ExitCode {
    eprintln!("{why}");
    ExitCode::FAILURE
}

fn serve(mut stream: UnixStream) -> Result<(), String> {
    let uid = beize_varlink::peer_uid(&stream).map_err(|e| format!("who asks: {e}"))?;
    let runtime = open(format!("/run/user/{uid}"), directory(), Mode::empty())
        .map_err(|e| format!("the runtime directory of {uid}: {e}"))?;
    theirs(&runtime, uid)?;
    // Of one before whose server was ended: it leads nowhere.
    while let Some(old) = mounted(&runtime)? {
        detach(&old).map_err(|e| format!("the mount before: {e}"))?;
    }
    let place = place(&runtime).map_err(|e| format!("{DOCUMENTS}: {e}"))?;
    theirs(&place, uid)?;
    let device = mount(&place, uid).map_err(|e| format!("mounting for {uid}: {e}"))?;
    let there = mounted(&runtime)?.ok_or("the mount is not where it was put")?;
    let sent = send(&stream, device.as_fd()).map_err(|e| format!("answering {uid}: {e}"));
    // Only its end is the portal's: held here, the file system would not
    // notice that the portal is gone.
    drop(device);
    if sent.is_ok() {
        // Nothing comes but the end.
        let _ = stream.read(&mut [0]);
    }
    detach(&there).map_err(|e| format!("unmounting: {e}"))?;
    sent
}

fn directory() -> OFlags {
    OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

/// The place in it, or what is mounted there; a link is neither.
fn place(runtime: &OwnedFd) -> rustix::io::Result<OwnedFd> {
    openat(runtime, DOCUMENTS, directory(), Mode::empty())
}

/// What is mounted at the place, if anything is. The kernel answers for a
/// mount without asking the program behind it, which may be gone.
fn mounted(runtime: &OwnedFd) -> Result<Option<OwnedFd>, String> {
    let there = match place(runtime) {
        Ok(there) => there,
        Err(Errno::NOENT) => return Ok(None),
        Err(e) => return Err(format!("{DOCUMENTS}: {e}")),
    };
    let flags = AtFlags::EMPTY_PATH | AtFlags::STATX_DONT_SYNC;
    match statx(&there, c"", flags, StatxFlags::empty()) {
        Ok(found) if !found.stx_attributes.contains(StatxAttributes::MOUNT_ROOT) => Ok(None),
        Ok(_) | Err(Errno::NOTCONN | Errno::CONNABORTED) => Ok(Some(there)),
        Err(e) => Err(format!("{DOCUMENTS}: {e}")),
    }
}

fn theirs(directory: &OwnedFd, uid: u32) -> Result<(), String> {
    let found = statx(directory, c"", AtFlags::EMPTY_PATH, StatxFlags::UID)
        .map_err(|e| format!("whose directory it is: {e}"))?;
    if found.stx_uid != uid {
        return Err(format!("a directory of {}, not of {uid}", found.stx_uid));
    }
    Ok(())
}

/// Mounts a new file system on `place`; its other end.
fn mount(place: &OwnedFd, uid: u32) -> rustix::io::Result<OwnedFd> {
    let device = open("/dev/fuse", OFlags::RDWR | OFlags::CLOEXEC, Mode::empty())?;
    let new = fsopen("fuse", FsOpenFlags::FSOPEN_CLOEXEC)?;
    fsconfig_set_string(&new, "source", "portal")?;
    fsconfig_set_string(&new, "subtype", "portal")?;
    fsconfig_set_fd(&new, "fd", &device)?;
    // A directory only its owner enters.
    fsconfig_set_string(&new, "rootmode", "40700")?;
    fsconfig_set_string(&new, "user_id", uid.to_string())?;
    fsconfig_set_string(&new, "group_id", "0")?;
    // The service manager, as root, puts an app's part of it into its
    // sandbox. The runtime directory lets in nobody else.
    fsconfig_set_flag(&new, "allow_other")?;
    fsconfig_create(&new)?;
    let mount = fsmount(
        &new,
        FsMountFlags::FSMOUNT_CLOEXEC,
        MountAttrFlags::MOUNT_ATTR_NOSUID
            | MountAttrFlags::MOUNT_ATTR_NODEV
            | MountAttrFlags::MOUNT_ATTR_NOEXEC,
    )?;
    move_mount(
        &mount,
        "",
        place,
        "",
        MoveMountFlags::MOVE_MOUNT_F_EMPTY_PATH | MoveMountFlags::MOVE_MOUNT_T_EMPTY_PATH,
    )?;
    Ok(device)
}

/// Unmounts what the descriptor is, whatever lies at its path by now.
fn detach(there: &OwnedFd) -> rustix::io::Result<()> {
    let path = format!("/proc/self/fd/{}", there.as_raw_fd());
    match unmount(path, UnmountFlags::DETACH) {
        // Somebody else did.
        Err(Errno::INVAL) => Ok(()),
        done => done,
    }
}

fn send(stream: &UnixStream, device: BorrowedFd<'_>) -> rustix::io::Result<()> {
    let devices = [device];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    control.push(SendAncillaryMessage::ScmRights(&devices));
    sendmsg(
        stream,
        &[IoSlice::new(&[0])],
        &mut control,
        SendFlags::NOSIGNAL,
    )
    .map(drop)
}
