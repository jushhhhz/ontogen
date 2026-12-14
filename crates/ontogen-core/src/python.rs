//! Choose a working Python 3 before starting any project code.
use std::io;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
const OPTIONS: &[&[&str]] = &[&["py", "-3"], &["python"]];
#[cfg(not(windows))]
const OPTIONS: &[&[&str]] = &[&["python3"], &["python"]];

pub(crate) fn candidates() -> impl Iterator<Item = Command> {
    OPTIONS.iter().map(|args| {
        let mut cmd = Command::new(args[0]);
        cmd.args(&args[1..]);
        cmd
    })
}

fn choose(options: &[&[&str]], works: impl Fn(&[&str]) -> bool) -> io::Result<Command> {
    for argv in options {
        if works(argv) {
            let mut cmd = Command::new(argv[0]);
            cmd.args(&argv[1..]);
            return Ok(cmd);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "No working Python 3 interpreter on PATH",
    ))
}

pub(crate) fn command() -> io::Result<Command> {
    choose(OPTIONS, |args| {
        let Ok(mut child) = Command::new(args[0])
            .args(&args[1..])
            .args([
                "-I",
                "-S",
                "-c",
                "import sys; sys.exit(sys.version_info.major != 3)",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) if start.elapsed() < Duration::from_secs(3) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_broken_launcher_without_forwarding_its_flags() {
        let options: &[&[&str]] = &[&["py", "-3"], &["python"]];
        let cmd = choose(options, |args| args[0] == "python").unwrap();
        assert_eq!(cmd.get_program(), "python");
        assert_eq!(cmd.get_args().count(), 0);
        let cmd = choose(options, |_| true).unwrap();
        assert_eq!(cmd.get_args().next().unwrap(), "-3");
        assert!(choose(options, |_| false).is_err());
    }
}
