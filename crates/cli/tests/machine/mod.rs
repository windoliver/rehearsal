//! The release target of the machine the tests run on, as the plugin's launcher should
//! name it: asked of the machine when the test runs, not taken from the target the test
//! was compiled for. Under Rosetta an x86_64 test binary runs on an Apple Silicon Mac,
//! and that Mac still wants the Apple Silicon archive (issue 325).
//!
//! macOS is asked `hw.optional.arm64`, which an Apple Silicon Mac answers 1 to whether or
//! not the asking process is translated; an Intel Mac does not know the name, or answers
//! 0. The launcher asks a different question (`sysctl.proc_translated`), so under Rosetta,
//! where that answer decides, the two check each other. Elsewhere `uname` decides.

use std::process::Command;

fn ask(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// This machine's target, as `rehearsal-<version>-<target>.tar.gz` names it.
pub fn target() -> String {
    match std::env::consts::OS {
        "macos" => match ask("/usr/sbin/sysctl", &["-n", "hw.optional.arm64"]).as_str() {
            "1" => "aarch64-apple-darwin".into(),
            _ => "x86_64-apple-darwin".into(),
        },
        "linux" => match ask("uname", &["-m"]).as_str() {
            "x86_64" => "x86_64-unknown-linux-gnu".into(),
            "aarch64" | "arm64" => "aarch64-unknown-linux-gnu".into(),
            other => panic!("there is no release for Linux {other}"),
        },
        other => panic!("there is no release for {other}"),
    }
}
