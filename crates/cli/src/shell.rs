//! The server shell's commands (design §11, "Every command and tool"): `up`, `down`,
//! `status` and `set`, and `serve`, the detached server that `up` starts.

use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::process::{Command as Process, ExitCode, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use server::commands::{Command, CommandModule, Context};
use server::settings::{self, SetError};
use server::{Bind, Down, Options, Status, client, folder, status};

use crate::modules;
use crate::update::{self, Theirs};

/// The server shell's command module.
pub fn module() -> CommandModule {
    CommandModule {
        name: "server",
        commands: vec![
            Command {
                name: "up",
                about: "Start the server for this data folder, or print the URL of the one running; --open opens it in your browser. Replaces an older copy's server",
                hidden: false,
                run: up,
            },
            Command {
                name: "down",
                about: "Ask the server to stop, over its own port",
                hidden: false,
                run: down,
            },
            Command {
                name: "status",
                about: "Whether a server runs, its URL and version, the queue and any paused job",
                hidden: false,
                run: show_status,
            },
            Command {
                name: "set",
                about: "set <key> <value>: write one setting to settings.toml",
                hidden: false,
                run: set,
            },
            Command {
                name: "serve",
                about: "The server itself, as `up` starts it",
                hidden: true,
                run: serve,
            },
        ],
    }
}

/// How long `up` waits for a server to be ready, its own or one starting elsewhere.
const READY_WAIT: Duration = Duration::from_secs(60);

/// `rehearsal up`: reuse the server that answers for this folder, or start one, detached.
/// Several at once leave one server: only the process that takes the folder lock serves,
/// and the others print its URL.
///
/// A server started by an older copy is stopped and replaced, so an update takes effect.
/// One started by a newer copy is left running: this copy may not be able to open a folder
/// that it has changed.
///
/// When someone is there, in a terminal or after `--open`, it first looks for a newer
/// release. It installs one by itself and hands over to it, and goes on offline. A command
/// that starts the server with nobody there does not look.
fn up(ctx: &Context, args: &[String]) -> ExitCode {
    let open = match args {
        [] => false,
        [flag] if flag == "--open" => true,
        _ => {
            eprintln!("usage: rehearsal up [--open]");
            return ExitCode::from(2);
        }
    };
    let root = &ctx.data;
    if (open || std::io::stdout().is_terminal())
        && let Some(done) = update::hand_over(ctx, &update::look(), args)
    {
        return done;
    }
    let mut deadline = Instant::now() + READY_WAIT;
    let mut key_ready = false;
    loop {
        if let Some(file) = client::running_server(root) {
            match update::compare(ctx.version, update::build(), store::SCHEMA_VERSION, &file) {
                Theirs::Same => {}
                Theirs::Newer => eprintln!(
                    "A newer copy ({}) runs this folder, so its server was left running. This \
                     copy is {}.",
                    file.version, ctx.version
                ),
                Theirs::Older => {
                    match server::stop(root, &file) {
                        Ok(()) => eprintln!("Stopped the older server ({}).", file.version),
                        // Another `up` stopped it first.
                        Err(_) if !client::healthy(&file) => {}
                        Err(e) => {
                            eprintln!("rehearsal up: an older server runs this folder, and {e}");
                            return ExitCode::FAILURE;
                        }
                    }
                    continue;
                }
            }
            println!("Rehearsal is running at {}", file.url);
            screens_link(&file, open);
            show_phrase(root);
            return ExitCode::SUCCESS;
        }
        if folder::lock_is_free(root) {
            if !key_ready {
                if let Err(why) = ready_key(root) {
                    eprintln!("rehearsal up: {why}");
                    return ExitCode::FAILURE;
                }
                key_ready = true;
                // The wait counts from here: a person may have taken a while to answer.
                deadline = Instant::now() + READY_WAIT;
            }
            match launch(ctx) {
                Launch::Ready(url) => {
                    println!("Rehearsal is running at {url}");
                    if let Some(file) = folder::read_server_file(root) {
                        screens_link(&file, open);
                    }
                    show_phrase(root);
                    return ExitCode::SUCCESS;
                }
                Launch::Held => {}
                Launch::Failed(why) => {
                    eprintln!("rehearsal up: {why}");
                    return ExitCode::FAILURE;
                }
            }
        }
        if Instant::now() > deadline {
            eprintln!(
                "rehearsal up: a server holds the lock on {} but did not answer within {} s",
                root.display(),
                READY_WAIT.as_secs()
            );
            return ExitCode::FAILURE;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Package 6.3, build 9: the recovery phrase of a key made with no terminal to show it
/// on, shown once, on the first `up` in a terminal.
fn show_phrase(root: &std::path::Path) {
    if !std::io::stdout().is_terminal() {
        return;
    }
    match privacy::keys::take_waiting_phrase(root) {
        Ok(Some(phrase)) => {
            println!();
            println!(
                "Your data is encrypted. This is the recovery phrase of its key, shown this once:"
            );
            println!();
            let words: Vec<&str> = phrase.split_whitespace().collect();
            for row in words.chunks(6) {
                println!("    {}", row.join(" "));
            }
            println!();
            println!(
                "Write it down and keep it apart from this computer. If the key is lost from \
                 {}, only this phrase opens your data again.",
                privacy::keys::kept_in()
            );
        }
        Ok(None) => {}
        Err(e) => eprintln!("rehearsal up: the recovery phrase could not be shown: {e}"),
    }
}

/// How long the key may take before `up` says what it waits for.
const KEY_NOTICE: Duration = Duration::from_secs(2);

/// Before this copy starts a server: reach the folder's key here, where a person can see
/// what happens, and wait as long as they take. After an update macOS asks, in a dialog,
/// whether the new copy may use the keychain item, and nothing comes back until they
/// answer; the server, started out of sight, would wait on it unexplained. Once they
/// choose Always Allow, the server, the same program, reads the key without asking. A
/// folder whose key is gone opens again with its recovery phrase (package 6.3).
fn ready_key(root: &std::path::Path) -> Result<(), String> {
    let (found, said) = mpsc::channel();
    let folder = root.to_owned();
    thread::spawn(move || {
        let _ = found.send(store::key::find(&folder));
    });
    let key = match said.recv_timeout(KEY_NOTICE) {
        Ok(key) => key,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            eprintln!(
                "Waiting for the key to your data, kept in {}. If a dialog asks whether \
                 rehearsal may use \"{}\", choose Always Allow. macOS asks again after each \
                 update.",
                privacy::keys::kept_in(),
                privacy::keys::SERVICE
            );
            said.recv()
                .map_err(|_| "the key could not be read".to_owned())?
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("the key could not be read".into()),
    }?;
    if key.is_none() && privacy::keys::is_locked(root) {
        return restore_key(root);
    }
    Ok(())
}

/// Package 6.3: ask for the recovery phrase of a folder whose key is not in the keychain,
/// and put the key back.
fn restore_key(root: &std::path::Path) -> Result<(), String> {
    let gone = format!(
        "the data in {} is encrypted and its key is not in {}",
        root.display(),
        privacy::keys::kept_in()
    );
    if !std::io::stdin().is_terminal() {
        return Err(format!(
            "{gone}. Run `rehearsal up` in a terminal to enter its recovery phrase."
        ));
    }
    println!("{gone}.");
    print!("Type its recovery phrase, 24 words: ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let line = zeroize::Zeroizing::new(line);
    privacy::keys::restore(root, &line)?;
    println!("The key is back in {}.", privacy::keys::kept_in());
    Ok(())
}

/// The link that opens the screens in a browser (package 2.4): it carries the token once,
/// and the server swaps it for a cookie and sends the browser on to `/`, the first screen
/// that works: Today once the server fills it, Sources until then (issue 54).
///
/// With `--open` the link goes to the browser and is never printed, so an agent that starts
/// the server never sees the token (first run in one chat, sentence 1).
fn screens_link(file: &server::ServerFile, open: bool) {
    let link = format!("{}?token={}", file.url, file.token);
    if !open {
        println!("Open the screens: {link}");
        return;
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let opened = Process::new(opener)
        .arg(&link)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if opened.is_ok_and(|s| s.success()) {
        println!("Opened the screens in your browser.");
    } else {
        println!("No browser opened. Run `rehearsal up` in your own terminal for the link.");
    }
}

enum Launch {
    Ready(String),
    /// Another process took the lock first.
    Held,
    Failed(String),
}

/// Start `rehearsal serve` in its own process group, and read the one line it prints.
fn launch(ctx: &Context) -> Launch {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return Launch::Failed(format!("cannot find this program's own file: {e}")),
    };
    let mut command = Process::new(exe);
    command
        .arg("--data")
        .arg(&ctx.data)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Detached from the terminal's process group, so it outlives this command.
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return Launch::Failed(format!("the server could not be started: {e}")),
    };
    let stdout = child.stdout.take().expect("a piped stdout");
    let (said, heard) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = said.send(line);
    });
    let line = match heard.recv_timeout(READY_WAIT) {
        Ok(line) => line,
        Err(_) => {
            return Launch::Failed(format!(
                "the server did not say it was ready within {} s",
                READY_WAIT.as_secs()
            ));
        }
    };
    let line = line.trim_end();
    if let Some(url) = line.strip_prefix("ready ") {
        // Left running: it is the server now.
        return Launch::Ready(url.to_owned());
    }
    let _ = child.wait();
    match line.strip_prefix("error ") {
        _ if line == "held" => Launch::Held,
        Some(why) => Launch::Failed(why.to_owned()),
        None => Launch::Failed("the server stopped before it was ready".into()),
    }
}

/// `rehearsal serve`: the server. It prints one line, `ready <url>`, `held` or
/// `error <why>`, and then never writes to its output again.
fn serve(ctx: &Context, _args: &[String]) -> ExitCode {
    let say = |line: String| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", line.replace('\n', " "));
        let _ = out.flush();
    };
    // Package 6.3: the folder's key, made and its data encrypted before anything opens
    // it, holding the folder lock.
    match prepare(&ctx.data) {
        Ok(true) => {}
        Ok(false) => {
            say("held".into());
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            say(format!("error {e}"));
            return ExitCode::FAILURE;
        }
    }
    let options = Options::new(&ctx.data, ctx.version)
        .build(update::build())
        .routes(modules::routes())
        .jobs(modules::jobs());
    let bound = match server::bind(options) {
        Ok(Bind::Bound(bound)) => bound,
        Ok(Bind::Held) => {
            say("held".into());
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            say(format!("error {e}"));
            return ExitCode::FAILURE;
        }
    };
    // Install bundled packs once, holding the folder lock, before serving.
    if let Err(e) = server::pack_routes::start(&ctx.data) {
        say(format!("error {e:#}"));
        return ExitCode::FAILURE;
    }
    match bound.publish() {
        Ok(running) => {
            say(format!("ready {}", running.info().url));
            running.wait();
            // Package 6.3: "Delete everything" on the Sources screen, once stopped.
            if let Ok(Some(_lock)) = folder::FolderLock::try_take(&ctx.data)
                && let Err(e) = server::privacy_routes::wipe_if_asked(&ctx.data)
            {
                eprintln!("rehearsal serve: the wipe did not finish: {e:#}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            say(format!("error {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Give the folder its key and encrypt what was written before, holding its lock. False
/// when another process holds the lock.
fn prepare(root: &std::path::Path) -> Result<bool, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let Some(_lock) = folder::FolderLock::try_take(root).map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    server::privacy_routes::forget_stale_wipe(root);
    match privacy::keys::prepare(root, false) {
        Ok(_) => Ok(true),
        Err(privacy::keys::PrepareError::Locked) => Err(format!(
            "the data in {} is encrypted and its key is not in {}. Run `rehearsal up` in a \
             terminal to enter its recovery phrase; nothing was changed.",
            root.display(),
            privacy::keys::kept_in()
        )),
        Err(privacy::keys::PrepareError::Failed(why)) => Err(why),
    }
}

/// `rehearsal down`.
fn down(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal down");
        return ExitCode::from(2);
    }
    match server::down(&ctx.data) {
        Ok(Down::Stopped { url }) => println!("Stopped the server at {url}."),
        Ok(Down::Stale) => println!(
            "server.json was stale: no server held the lock on {}. Deleted it; nothing was \
             signalled.",
            ctx.data.display()
        ),
        Ok(Down::NotRunning) => println!("No server is running for {}.", ctx.data.display()),
        Err(e) => {
            eprintln!("rehearsal down: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// `rehearsal status`: from the running server if one answers, else from the folder.
fn show_status(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal status");
        return ExitCode::from(2);
    }
    let found = match client::running_server(&ctx.data) {
        Some(file) => client::request(&file, "GET", "/status", Duration::from_secs(10))
            .map_err(|e| e.to_string())
            .and_then(|reply| {
                if reply.status != 200 {
                    return Err(format!(
                        "the server answered {}: {}",
                        reply.status, reply.body
                    ));
                }
                serde_json::from_str::<Status>(&reply.body).map_err(|e| e.to_string())
            }),
        None => status::offline(&ctx.data),
    };
    match found {
        Ok(status) => {
            print!("{}", status.render());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal status: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `rehearsal set <key> <value>`.
fn set(ctx: &Context, args: &[String]) -> ExitCode {
    let [key, value] = args else {
        eprintln!(
            "usage: rehearsal set <key> <value>\nThe settings are: {}.",
            settings::known_keys().join(", ")
        );
        return ExitCode::from(2);
    };
    match settings::set(&ctx.data, key, value) {
        Ok(()) => {
            println!(
                "Set {key} in {}.",
                ctx.data.join(folder::SETTINGS_FILE).display()
            );
            ExitCode::SUCCESS
        }
        Err(e @ (SetError::UnknownKey(_) | SetError::BadValue { .. })) => {
            eprintln!("rehearsal set: {e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("rehearsal set: {e}");
            ExitCode::FAILURE
        }
    }
}
