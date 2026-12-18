//! Updates: which copy of the app runs a folder, whether a newer release is out, and
//! putting it in place. `up`, in a terminal or with `--open`, installs a newer release by
//! itself and hands over to it. `rehearsal update` does the same when you ask.
//!
//! The list of releases is `integrations/claude/release.pins` on `main`, the file
//! `install.sh` and the plugin's launcher trust. Reading it is one GET that carries nothing
//! about you, your folder or this copy. An update can change how the data is kept, and an
//! older version cannot open the folder after that, so the store copies the database to
//! `snapshots/` before it changes it.
//!
//! The installing is `install.sh`, carried in this program, so there is one check of a
//! download against its pinned hash.

use std::cmp::Ordering;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use server::commands::{Command, CommandModule, Context};
use server::{ServerFile, client};

pub fn module() -> CommandModule {
    CommandModule {
        name: "update",
        commands: vec![Command {
            name: "update",
            about: "update   Install the newest release over this copy and restart the server. `up` does this by itself",
            hidden: false,
            run,
        }],
    }
}

/// The commit this program was built from: its time in seconds, then its hash, and a
/// digest of any uncommitted change. `./start` and `release/build` give it, from
/// `release/build-id`. None in a plain `cargo build`, or with no git checkout to read.
pub fn build() -> Option<&'static str> {
    option_env!("REHEARSAL_BUILD").filter(|id| !id.is_empty())
}

const VERSION: &str = env!("CARGO_PKG_VERSION");
const INSTALL: &str = include_str!("../../../install.sh");
/// Where the launcher and its pins are, as in `install.sh`.
const FROM: &str =
    "https://raw.githubusercontent.com/windoliver/rehearsal/main/integrations/claude";
/// Replaces [`FROM`], for a mirror or a test. Set to nothing, `up` never looks.
const FROM_ENV: &str = "REHEARSAL_INSTALL_FROM";
/// The plugin's launcher names its folder here.
const PLUGIN_ENV: &str = "REHEARSAL_PLUGIN_DIR";
/// How long `up` waits for the list of releases, from when it starts.
const LOOK: Duration = Duration::from_secs(3);

/// The copy that started a server, beside this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theirs {
    Same,
    Older,
    Newer,
}

/// Which copy `file`'s server is from. A server that reads a newer schema is newer, as this
/// copy could not open the folder after it. Then the release decides, then the commit.
/// Two builds of one commit differ by what was not committed: the one asked for now wins.
pub fn compare(version: &str, build: Option<&str>, schema: u32, file: &ServerFile) -> Theirs {
    if file.schema.is_some_and(|theirs| theirs > schema) {
        return Theirs::Newer;
    }
    match numbers(&file.version).cmp(&numbers(version)) {
        Ordering::Greater => return Theirs::Newer,
        Ordering::Less => return Theirs::Older,
        Ordering::Equal => {}
    }
    let made = |build: &str| build.split('-').next().and_then(|t| t.parse::<i64>().ok());
    match (build, file.build.as_deref()) {
        // A plain `cargo build` does not know its commit, so it replaces nothing.
        (None, _) => Theirs::Same,
        (Some(_), None) => Theirs::Older,
        (Some(mine), Some(theirs)) if mine == theirs => Theirs::Same,
        (Some(mine), Some(theirs)) if made(theirs) > made(mine) => Theirs::Newer,
        (Some(_), Some(_)) => Theirs::Older,
    }
}

/// `1.2.3`, and nothing else.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|part| {
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    });
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

/// How this copy came here, which says how it is updated.
enum Origin {
    Installed(PathBuf),
    /// The plugin's launcher fetched it. The plugin's skills and the release it pins
    /// belong together, so the plugin is what is updated.
    Plugin(PathBuf),
    /// Cargo built it in a checkout. Windows has no release, so a copy there was built too.
    Built,
}

impl Origin {
    fn of_this_copy() -> Result<Origin, String> {
        if let Some(dir) = std::env::var_os(PLUGIN_ENV).filter(|dir| !dir.is_empty()) {
            return Ok(Origin::Plugin(dir.into()));
        }
        let exe = std::env::current_exe()
            .and_then(|exe| exe.canonicalize())
            .map_err(|e| format!("cannot find this program's own file: {e}"))?;
        // Cargo keeps its lock beside what it builds.
        let built = exe.with_file_name(".cargo-lock").is_file();
        Ok(if built || cfg!(windows) {
            Origin::Built
        } else {
            Origin::Installed(exe)
        })
    }

    /// The command that updates it.
    fn how(&self) -> String {
        match self {
            Origin::Installed(_) => "rehearsal update".into(),
            Origin::Plugin(dir) => format!(
                "git -C '{}' pull --ff-only",
                dir.display().to_string().replace('\'', r"'\''")
            ),
            Origin::Built => "./start update".into(),
        }
    }
}

/// The `start` of the checkout the plugin is in, `integrations/claude` in it. The launcher
/// names its folder whole, so its parents are the checkout's.
fn checkout_start(plugin: &Path) -> Option<PathBuf> {
    let start = plugin.parent()?.parent()?.join("start");
    start.is_file().then_some(start)
}

fn address() -> Option<String> {
    match std::env::var(FROM_ENV) {
        Ok(from) => Some(from).filter(|from| !from.is_empty()),
        Err(_) => Some(FROM.into()),
    }
}

/// The newest release: the version the list at `from` pins. Only its three numbers are
/// taken from what comes back.
fn newest(from: &str, wait: Duration) -> Result<[u64; 3], String> {
    let failed = |e: reqwest::Error| e.without_url().to_string();
    let reply = reqwest::blocking::Client::builder()
        .timeout(wait)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .and_then(|http| http.get(format!("{from}/release.pins")).send())
        .and_then(|reply| reply.error_for_status())
        .map_err(failed)?;
    let mut pins = String::new();
    reply
        .take(64 * 1024)
        .read_to_string(&mut pins)
        .map_err(|e| e.to_string())?;
    pins.lines()
        .find_map(|line| numbers(line.strip_prefix("version ")?))
        .ok_or_else(|| "it names no version".into())
}

fn shown([major, minor, patch]: [u64; 3]) -> String {
    format!("{major}.{minor}.{patch}")
}

/// A look for a newer release, on its own thread.
pub struct Look {
    found: Receiver<[u64; 3]>,
    until: Instant,
}

/// Start looking. A copy built in a checkout looks for none.
pub fn look() -> Look {
    let (say, found) = mpsc::channel();
    thread::spawn(move || {
        if !matches!(
            Origin::of_this_copy(),
            Ok(Origin::Installed(_) | Origin::Plugin(_))
        ) {
            return;
        }
        let newest = address().and_then(|from| newest(&from, LOOK).ok());
        if let Some(newest) = newest.filter(|newest| Some(*newest) > numbers(VERSION)) {
            let _ = say.send(newest);
        }
    });
    Look {
        found,
        until: Instant::now() + LOOK,
    }
}

impl Look {
    /// The newer release. None when there is none, or when the list could not be read in
    /// time: `up` works offline.
    fn newer(&self) -> Option<[u64; 3]> {
        self.found
            .recv_timeout(self.until.saturating_duration_since(Instant::now()))
            .ok()
    }
}

/// `up`'s first step: when `look` finds a newer release, put it in place and run `up` with
/// it, which replaces the server this copy started. None when there is none, or when it
/// could not be put in place: then this copy goes on.
pub fn hand_over(ctx: &Context, look: &Look, args: &[String]) -> Option<ExitCode> {
    let newest = shown(look.newer()?);
    let origin = Origin::of_this_copy().ok()?;
    let next = match &origin {
        Origin::Installed(exe) => {
            let installed = address()
                .ok_or_else(|| format!("{FROM_ENV} is set to nothing"))
                .and_then(|from| install(exe, &from));
            match installed {
                Ok(installed) => println!("Updated Rehearsal from {VERSION} to {installed}."),
                Err(why) => {
                    eprintln!(
                        "Rehearsal {newest} could not be installed, so this copy ({VERSION}) \
                         runs: {why}. To try again: rehearsal update"
                    );
                    return None;
                }
            }
            exe.clone()
        }
        // The plugin's skills and the release it pins change together, with its checkout.
        Origin::Plugin(dir) => {
            let Some(start) = checkout_start(dir) else {
                println!(
                    "Rehearsal {newest} is out, and this is {VERSION}. To install it: {}",
                    origin.how()
                );
                return None;
            };
            let said = Process::new(&start)
                .arg("update")
                .stdin(Stdio::null())
                .stderr(Stdio::inherit())
                .output()
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
                .unwrap_or_default();
            if !said.starts_with("Updated this checkout") {
                println!("Rehearsal {newest} is out, and this is {VERSION}. {said}");
                return None;
            }
            println!("{said}");
            dir.join("bin/rehearsal")
        }
        Origin::Built => return None,
    };
    let up = Process::new(&next)
        .arg("--data")
        .arg(&ctx.data)
        .arg("up")
        .args(args)
        // It was just put in place, so it does not look again.
        .env(FROM_ENV, "")
        .status();
    Some(match up {
        Ok(up) if up.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("rehearsal up: the new copy could not be started: {e}");
            ExitCode::FAILURE
        }
    })
}

fn run(ctx: &Context, args: &[String]) -> ExitCode {
    match args {
        [] => {}
        // What it took before it installed by itself.
        [flag] if flag == "--yes" => {}
        _ => {
            eprintln!("usage: rehearsal update");
            return ExitCode::from(2);
        }
    }
    match update(ctx) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("rehearsal update: {why}");
            ExitCode::FAILURE
        }
    }
}

fn update(ctx: &Context) -> Result<ExitCode, String> {
    let origin = Origin::of_this_copy()?;
    let exe = match &origin {
        Origin::Installed(exe) => exe,
        Origin::Plugin(_) => {
            return Err(format!(
                "the plugin brings its own release. Update your copy of the plugin, then run \
                 `rehearsal up --open` again: {}",
                origin.how()
            ));
        }
        Origin::Built => {
            return Err(format!(
                "this copy was built in a checkout. In that folder, bring main in and build it \
                 again: {}",
                origin.how()
            ));
        }
    };
    let from = address().ok_or_else(|| format!("{FROM_ENV} is set to nothing"))?;
    let newest = newest(&from, Duration::from_secs(30))
        .map_err(|why| format!("the list of releases could not be read: {why}"))?;
    if Some(newest) <= numbers(VERSION) {
        println!("Rehearsal {VERSION} is up to date: there is no newer release.");
        return Ok(ExitCode::SUCCESS);
    }
    let installed = install(exe, &from)
        .map_err(|why| format!("{why}. Rehearsal {VERSION} is still installed."))?;
    println!("Updated Rehearsal from {VERSION} to {installed}.");

    // The new copy replaces the server this one, or an older one, started. The page that
    // is open belongs to that server, so a new one opens.
    if client::running_server(&ctx.data).is_none() {
        println!("Start it with: rehearsal up");
        return Ok(ExitCode::SUCCESS);
    }
    let up = Process::new(exe)
        .arg("--data")
        .arg(&ctx.data)
        .args(["up", "--open"])
        .env(FROM_ENV, "")
        .status()
        .map_err(|e| format!("the new copy could not be started: {e}"))?;
    Ok(if up.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Run `install.sh` for this copy's folder. It checks the download and puts it in place
/// whole, or leaves this copy as it is. Returns the version that is there now.
fn install(exe: &Path, from: &str) -> Result<String, String> {
    let (Some(dir), Some("rehearsal")) = (exe.parent(), exe.file_name().and_then(|n| n.to_str()))
    else {
        return Err(format!(
            "an update replaces a file named rehearsal, and this copy is {}",
            exe.display()
        ));
    };
    let done = Process::new("/bin/sh")
        .arg("-c")
        .arg(INSTALL)
        .env("REHEARSAL_INSTALL_DIR", dir)
        .env(FROM_ENV, from)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("the installer could not be run: {e}"))?;
    if !done.success() {
        return Err("the release was not installed".into());
    }
    let said = Process::new(exe)
        .arg("--version")
        .output()
        .map_err(|e| format!("the new copy could not be run: {e}"))?;
    String::from_utf8_lossy(&said.stdout)
        .trim()
        .strip_prefix("rehearsal ")
        .map(str::to_owned)
        .ok_or_else(|| "the new copy did not say its version".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_older_by_its_release_then_by_its_commit() {
        let file = |version: &str, build: Option<&str>, schema: Option<u32>| ServerFile {
            port: 1,
            url: String::new(),
            token: String::new(),
            version: version.into(),
            build: build.map(Into::into),
            schema,
        };
        let mine = |theirs: &ServerFile| compare("0.2.0", Some("200-bbb"), 8, theirs);

        // v0.1.0 says neither its commit nor its schema.
        assert_eq!(mine(&file("0.1.0", None, None)), Theirs::Older);
        assert_eq!(
            mine(&file("0.10.0", None, None)),
            Theirs::Newer,
            "as numbers"
        );
        assert_eq!(mine(&file("0.2.0", Some("200-bbb"), Some(8))), Theirs::Same);
        assert_eq!(
            mine(&file("0.2.0", Some("100-aaa"), Some(8))),
            Theirs::Older
        );
        assert_eq!(
            mine(&file("0.2.0", Some("1000-ccc"), Some(8))),
            Theirs::Newer
        );
        // An edit since the commit, either way round: the copy asked for now.
        assert_eq!(
            mine(&file("0.2.0", Some("200-bbb-1f"), Some(8))),
            Theirs::Older
        );
        // This copy could not open the folder after it.
        assert_eq!(
            mine(&file("0.1.0", Some("100-aaa"), Some(9))),
            Theirs::Newer
        );
        // A build that does not know its commit leaves one of the same release alone.
        let theirs = file("0.2.0", Some("100-aaa"), Some(8));
        assert_eq!(compare("0.2.0", None, 8, &theirs), Theirs::Same);
        assert_eq!(mine(&file("0.2.0", None, None)), Theirs::Older);
    }

    #[test]
    fn a_version_is_three_numbers_and_nothing_else() {
        assert_eq!(numbers("0.12.3"), Some([0, 12, 3]));
        for other in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "+1.2.3",
            "1.2.3; rm",
            "1..3",
        ] {
            assert_eq!(numbers(other), None, "{other}");
        }
    }
}
