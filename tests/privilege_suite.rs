//! Real setgid executions, in a user namespace so that no root is needed.
//! Run with: cargo test --features wayland --test privilege_suite -- --ignored
#![cfg(all(target_os = "linux", feature = "wayland"))]

use deskdive::privilege::{self, InputAccess};
use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering::SeqCst},
    thread,
    time::Duration,
};

/// Stands in for `input`. Any ID covered by the subgid range works.
const GROUP: u32 = 4242;
const DEVICE: &str = "/dev/input/event0";
const CHILD: &str = "DESKDIVE_PRIVILEGE_CHILD";

// /dev/input becomes a private tmpfs, and so does the directory of the setgid
// copy, because /tmp is often mounted nosuid.
const SETUP: &str = r#"
set -eu
mount -t tmpfs -o mode=755 tmpfs /dev/input
printf secret >/dev/input/event0
printf secret >/dev/input/other
chown 0:"$2" /dev/input/event0 /dev/input/other
chmod 640 /dev/input/event0 /dev/input/other
mount -t tmpfs -o mode=755 tmpfs "$3"
cp "$1" "$3/deskdive"
chown 0:"$2" "$3/deskdive"
chmod 2755 "$3/deskdive"
mkdir -m 777 "$3/files"
cd "$3/files"
exec setpriv --reuid "$4" --regid "$5" --clear-groups --ambient-caps=-all --inh-caps=-all \
    "$3/deskdive" setgid_child --exact --ignored --nocapture --test-threads=1
"#;

#[test]
#[ignore = "needs unprivileged user namespaces and a subgid range"]
fn setgid_group_never_reaches_a_child_process() {
    let stage = tempfile::tempdir().unwrap();
    // SAFETY: neither call takes arguments or can fail.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let output = Command::new("unshare")
        .args(["--user", "--mount", "--map-auto", "--keep-caps"])
        .arg(format!("--map-user={uid}"))
        .arg(format!("--map-group={gid}"))
        .args(["setpriv", "--reuid=0", "--regid=0", "--clear-groups"])
        .args(["sh", "-c", SETUP, "sh"])
        .arg(std::env::current_exe().unwrap())
        .arg(GROUP.to_string())
        .arg(stage.path())
        .args([uid.to_string(), gid.to_string()])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn read_only(path: &Path) -> io::Result<File> {
    File::open(path)
}

static RAISED: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);

/// Holds the raised group until the spawning thread has finished its checks.
fn slow_open(path: &Path) -> io::Result<File> {
    // SAFETY: getegid takes no arguments and cannot fail.
    assert_eq!(unsafe { libc::getegid() }, GROUP);
    let file = File::open(path);
    RAISED.store(true, SeqCst);
    while !RELEASE.load(SeqCst) {
        thread::sleep(Duration::from_millis(1));
    }
    file
}

/// The `Gid:` line of a status file: real, effective, saved, filesystem.
fn gids(status: &str) -> Vec<u32> {
    let line = status.lines().find_map(|l| l.strip_prefix("Gid:")).unwrap();
    line.split_whitespace()
        .map(|g| g.parse().unwrap())
        .collect()
}

fn assert_clean_child(gid: u32, prepare: impl FnOnce(&mut Command)) {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        "cat /proc/self/status; ls -l /proc/self/fd; cat /dev/input/event0 2>&1; true",
    ]);
    prepare(&mut command);
    let text = String::from_utf8(command.output().unwrap().stdout).unwrap();
    assert_eq!(gids(&text), [gid; 4], "{text}");
    let groups = text.lines().find(|l| l.starts_with("Groups:")).unwrap();
    assert!(!groups.split_whitespace().any(|g| g == GROUP.to_string()));
    assert!(!text.contains("-> /dev/input"), "{text}");
    assert!(text.contains("Permission denied"), "{text}");
    assert!(!text.contains("secret"));
}

#[test]
#[ignore = "started by setgid_group_never_reaches_a_child_process"]
fn setgid_child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let device = Path::new(DEVICE);
    // SAFETY: neither call takes arguments or can fail.
    let (gid, elevated) = unsafe { (libc::getgid(), libc::getegid()) };
    assert_eq!(elevated, GROUP, "the setgid bit had no effect");
    assert_ne!(gid, GROUP);

    privilege::init().unwrap();
    let every_thread_is_dropped = || {
        for task in fs::read_dir("/proc/self/task").unwrap() {
            // A joined thread can still be listed for a moment.
            let Ok(status) = fs::read_to_string(task.unwrap().path().join("status")) else {
                continue;
            };
            assert_eq!(gids(&status), [gid, gid, GROUP, gid], "{status}");
        }
    };
    every_thread_is_dropped();
    assert_eq!(privilege::input_access(), InputAccess::Setgid);
    let denied = |result: io::Result<File>| {
        assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
    };
    denied(File::open(device));

    let held = privilege::open(device, read_only).unwrap();
    every_thread_is_dropped();
    // The group opens event nodes only.
    denied(privilege::open(Path::new("/dev/input/other"), read_only));

    // An already open device, and a second one being opened right now.
    let opening = thread::spawn(move || privilege::open(device, slow_open));
    while !RAISED.load(SeqCst) {
        assert!(!opening.is_finished(), "the device was never opened");
        thread::sleep(Duration::from_millis(1));
    }
    // std uses posix_spawn without a pre_exec hook, and fork with one.
    assert_clean_child(gid, |_| {});
    // SAFETY: the hook does nothing.
    assert_clean_child(gid, |command| unsafe {
        command.pre_exec(|| Ok(()));
    });
    denied(File::open(device));
    File::create("config").unwrap();
    assert_eq!(fs::metadata("config").unwrap().gid(), gid);
    RELEASE.store(true, SeqCst);
    opening.join().unwrap().unwrap();
    drop(held);
    every_thread_is_dropped();

    // Another process of the same user must not attach and take the group.
    // SAFETY: PR_GET_DUMPABLE takes no further arguments.
    assert_ne!(unsafe { libc::prctl(libc::PR_GET_DUMPABLE) }, 1);

    privilege::discard().unwrap();
    let status = fs::read_to_string("/proc/self/status").unwrap();
    assert_eq!(gids(&status), [gid; 4]);
    denied(privilege::open(device, read_only));
    assert_eq!(privilege::input_access(), InputAccess::Missing);
}
