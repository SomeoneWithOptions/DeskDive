//! Keep a setgid `input` install from sharing keyboard access.
//!
//! `/dev/input/event*` exposes every keystroke. A setgid binary may read it
//! without putting the user in the `input` group, but children inherit the
//! effective group. So [`init`] drops it before anything else runs, keeping only
//! the saved gid, and [`open`] raises it on one short-lived thread per device.
//! Without the setgid bit everything here is a no-op.
use std::{
    fs::File,
    io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    thread,
};

use libc::gid_t;

const DEVICES: &str = "/dev/input";
/// Tells setresgid to leave that ID alone.
const KEEP: gid_t = gid_t::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Gids {
    real: gid_t,
    effective: gid_t,
    saved: gid_t,
}

/// The calling thread's group IDs.
fn current() -> io::Result<Gids> {
    let (mut real, mut effective, mut saved) = (0, 0, 0);
    // SAFETY: three valid pointers to gid_t.
    if unsafe { libc::getresgid(&mut real, &mut effective, &mut saved) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Gids {
        real,
        effective,
        saved,
    })
}

fn verify(expected: Gids) -> io::Result<()> {
    if current()? == expected {
        Ok(())
    } else {
        Err(io::Error::other("unexpected group IDs after setresgid"))
    }
}

/// Change every thread of the process, then verify the calling one.
fn set_process(gids: Gids) -> io::Result<()> {
    // SAFETY: setresgid takes integers only.
    if unsafe { libc::setresgid(gids.real, gids.effective, gids.saved) } != 0 {
        return Err(io::Error::last_os_error());
    }
    verify(gids)
}

/// Change only the calling thread. The glibc wrapper would change all of them.
fn set_thread_effective(gids: Gids) -> io::Result<()> {
    // SAFETY: setresgid takes integers only.
    if unsafe { libc::syscall(libc::SYS_setresgid, KEEP, gids.effective, KEEP) } != 0 {
        return Err(io::Error::last_os_error());
    }
    verify(gids)
}

/// Drop a setgid group to the saved gid. Call first in `main`, before helpers
/// and threads, and exit on error: the process may still be elevated.
pub fn init() -> io::Result<()> {
    let gids = current()?;
    if gids.effective == gids.real {
        return Ok(());
    }
    // Only the Wayland monitor opens input devices.
    if !cfg!(feature = "wayland") {
        return discard();
    }
    set_process(Gids {
        effective: gids.real,
        ..gids
    })
}

/// Give up the setgid group for good. Required before loading foreign code,
/// which could otherwise raise the saved gid itself.
pub fn discard() -> io::Result<()> {
    let Gids {
        real,
        effective,
        saved,
    } = current()?;
    if effective == real && saved == real {
        return Ok(());
    }
    set_process(Gids {
        real,
        effective: real,
        saved: real,
    })
}

fn is_event_node(path: &Path) -> bool {
    path.parent() == Some(Path::new(DEVICES))
        && path
            .file_name()
            .and_then(|name| name.as_bytes().strip_prefix(b"event"))
            .is_some_and(|id| !id.is_empty() && id.iter().all(u8::is_ascii_digit))
}

/// Run `open` with the setgid group if there is one and `path` is an event
/// node. No other thread, and so no child process, ever holds the group.
pub fn open(path: &Path, open: fn(&Path) -> io::Result<File>) -> io::Result<File> {
    let dropped = current()?;
    if dropped.saved == dropped.effective || !is_event_node(path) {
        return open(path);
    }
    thread::scope(|scope| {
        thread::Builder::new()
            .name("input-open".into())
            .spawn_scoped(scope, || {
                let raised = set_thread_effective(Gids {
                    effective: dropped.saved,
                    ..dropped
                });
                let file = raised.and_then(|()| open(path));
                if set_thread_effective(dropped).is_err() {
                    std::process::abort();
                }
                file
            })?
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("input device open panicked")))
    })
}

/// Why this process can, or cannot, read input devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputAccess {
    /// Only this binary, through its setgid bit.
    Setgid,
    /// Every process of a user in the devices' group.
    Group,
    /// Every process of the user, through an ACL or the device mode.
    Shared,
    Missing,
}

/// Does not open any device.
pub fn input_access() -> InputAccess {
    let nodes: Vec<PathBuf> = std::fs::read_dir(DEVICES)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| is_event_node(path))
        .collect();
    // access(2) checks the real IDs, so it answers for the user's other
    // processes and ignores the setgid group.
    let shared = nodes.iter().find(|path| {
        std::ffi::CString::new(path.as_os_str().as_bytes())
            // SAFETY: a NUL-terminated path that outlives the call.
            .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::R_OK) } == 0)
    });
    match shared {
        Some(path) if path.metadata().is_ok_and(|node| in_group(node.gid())) => InputAccess::Group,
        Some(_) => InputAccess::Shared,
        None if current().is_ok_and(|gids| gids.saved != gids.real) => InputAccess::Setgid,
        None => InputAccess::Missing,
    }
}

fn in_group(gid: gid_t) -> bool {
    if current().is_ok_and(|gids| gids.real == gid) {
        return true;
    }
    // SAFETY: a zero size only queries the count.
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    let mut groups = vec![0; usize::try_from(count).unwrap_or(0)];
    // SAFETY: the buffer holds exactly `count` entries.
    let read = unsafe { libc::getgroups(groups.len() as libc::c_int, groups.as_mut_ptr()) };
    groups.truncate(usize::try_from(read).unwrap_or(0));
    groups.contains(&gid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_event_nodes_may_be_opened_with_the_group() {
        for path in ["/dev/input/event0", "/dev/input/event12"] {
            assert!(is_event_node(Path::new(path)), "{path}");
        }
        for path in [
            "/dev/input/event",
            "/dev/input/event1x",
            "/dev/input/mouse0",
            "/dev/input/by-id/event1",
            "/dev/input/../input/event1",
            "/dev/event1",
            "event1",
        ] {
            assert!(!is_event_node(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn ordinary_install_is_a_no_op() {
        let before = current().unwrap();
        assert_eq!(before.real, before.effective);
        init().unwrap();
        discard().unwrap();
        assert_eq!(current().unwrap(), before);

        let caller = |_: &Path| -> io::Result<File> {
            Err(io::Error::other(thread::current().name().unwrap_or("")))
        };
        let error = open(Path::new("/dev/input/event0"), caller).unwrap_err();
        assert_ne!(error.to_string(), "input-open");
        assert_ne!(input_access(), InputAccess::Setgid);
    }
}
