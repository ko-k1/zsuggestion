//! Starts the daemon the way a shell does: through a client command.

use std::fs;
use std::io::{ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use tempfile::tempdir;

fn zsuggestion(directory: &Path, subcommand: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zsuggestion"));
    command
        .arg(subcommand)
        .env("ZSUGGESTION_CONFIG", directory.join("config.toml"))
        .env("ZSUGGESTION_STATE_DIR", directory)
        .env("ZSUGGESTION_SOCKET", directory.join("zsuggestion.sock"))
        .stdout(Stdio::null());
    command
}

/// Zsh passes on the descriptors that it opened with `exec {fd}<`. If the daemon
/// kept one, whatever writes to it would never notice that the shell closed it.
#[test]
fn daemon_does_not_keep_the_descriptors_of_the_shell() {
    let directory = tempdir().unwrap();
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let inherited = reader.as_raw_fd();

    let mut client = zsuggestion(directory.path(), "doctor");
    // SAFETY: `fcntl` is async-signal-safe, and `reader` is open until the
    // client has exited.
    unsafe {
        client.pre_exec(move || {
            if libc::fcntl(inherited, libc::F_SETFD, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let started = client.status().unwrap();
    drop(reader);
    let written = writer.write_all(b"tick\n");
    // Also shows that the daemon was still running during the write.
    let stopped = zsuggestion(directory.path(), "stop").status().unwrap();

    assert!(started.success(), "the client did not start a daemon");
    assert!(stopped.success(), "the daemon was not running");
    assert_eq!(
        written.map_err(|error| error.kind()),
        Err(ErrorKind::BrokenPipe),
        "the daemon still holds the pipe"
    );
}
