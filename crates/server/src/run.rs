//! Starting and stopping the server (design §11, "What `rehearsal up` does"; §08, Server).
//!
//! [`bind`] takes the folder lock, opens the data folder (the store refuses data newer
//! than this binary and a database that fails its integrity check), binds 127.0.0.1 on a
//! free port, puts every job that was in flight back in the queue, and readies the
//! scheduler. [`Bound::publish`] writes `server.json` and starts serving; the first tick
//! runs each missed scheduled job once. The lock is held until the server is gone.

use std::fmt;
use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use axum::middleware;
use kernel::nouns::Time;
use schedule::{Clock, Duplicate, JobModule, JobTable, Jobs, Ran, Scheduler, SystemClock};
use store::{Db, OpenError};
use tokio::sync::watch;

use crate::events::Events;
use crate::folder::{self, FolderLock, ServerFile};
use crate::routes::{self, RouteModule, Routes};
use crate::settings::{self, Settings};
use crate::{guard, token};

/// What to start.
pub struct Options {
    root: PathBuf,
    version: String,
    build: Option<String>,
    routes: Vec<RouteModule>,
    jobs: Vec<JobModule>,
    clock: Arc<dyn Clock>,
    tick: Duration,
    use_lock: bool,
    record_pid: Option<u32>,
}

impl Options {
    /// A server for the data folder at `root`, reporting `version`. It serves the shell's
    /// own routes and has no scheduled jobs, until told otherwise. The binary passes the
    /// lists in `crates/cli/src/modules.rs`.
    pub fn new(root: &Path, version: impl Into<String>) -> Options {
        Options {
            root: root.to_path_buf(),
            version: version.into(),
            build: None,
            routes: vec![routes::core_routes()],
            jobs: Vec::new(),
            clock: Arc::new(SystemClock),
            tick: Duration::from_secs(1),
            use_lock: true,
            record_pid: None,
        }
    }

    /// The commit the program was built from, for [`ServerFile::build`].
    pub fn build(mut self, build: Option<&str>) -> Options {
        self.build = build.map(str::to_owned);
        self
    }

    /// Every route module, the shell's own included.
    pub fn routes(mut self, modules: Vec<RouteModule>) -> Options {
        self.routes = modules;
        self
    }

    /// Every scheduled job module.
    pub fn jobs(mut self, modules: Vec<JobModule>) -> Options {
        self.jobs = modules;
        self
    }

    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Options {
        self.clock = clock;
        self
    }

    /// How often the server looks for due jobs and a changed settings file.
    pub fn tick(mut self, tick: Duration) -> Options {
        self.tick = tick;
        self
    }

    /// The rules as first worded, and the process id this server records under them.
    #[cfg(feature = "first-wording")]
    pub fn first_wording(mut self, flaws: &[crate::FirstWording], pid: u32) -> Options {
        use crate::FirstWording;
        self.use_lock = !flaws.contains(&FirstWording::NoFolderLock);
        self.record_pid = flaws.contains(&FirstWording::DownSignalsPid).then_some(pid);
        self
    }
}

/// Why the server did not start. It holds no lock and wrote no `server.json`.
#[derive(Debug)]
pub enum StartError {
    /// Two modules register the same route or job.
    Registry(Duplicate),
    /// The data folder would not open: newer than this binary, or damaged.
    Open(OpenError),
    Io(String),
    Store(String),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Registry(d) => write!(f, "{d}"),
            StartError::Open(e) => write!(f, "{e}"),
            StartError::Io(e) => write!(f, "the server could not start: {e}"),
            StartError::Store(e) => write!(f, "the server could not start: {e}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<Duplicate> for StartError {
    fn from(d: Duplicate) -> StartError {
        StartError::Registry(d)
    }
}

impl From<std::io::Error> for StartError {
    fn from(e: std::io::Error) -> StartError {
        StartError::Io(e.to_string())
    }
}

impl From<kernel::api::StoreError> for StartError {
    fn from(e: kernel::api::StoreError) -> StartError {
        StartError::Store(e.0)
    }
}

/// What [`bind`] found.
pub enum Bind {
    /// This server has the lock and its port.
    Bound(Box<Bound>),
    /// Another server holds the folder lock.
    Held,
}

/// A server with the lock and a port, not yet serving and not yet in `server.json`.
pub struct Bound {
    root: PathBuf,
    version: String,
    build: Option<String>,
    routes: Routes,
    scheduler: Scheduler,
    clock: Arc<dyn Clock>,
    tick: Duration,
    record_pid: Option<u32>,
    lock: Option<FolderLock>,
    db: Db,
    listener: TcpListener,
    token: String,
}

/// Take the folder lock and a port. Two modules that register the same route or job
/// fail here, before anything is touched.
pub fn bind(options: Options) -> Result<Bind, StartError> {
    let routes = Routes::new(options.routes)?;
    let jobs = Jobs::new(options.jobs)?;
    let root = options.root;
    fs::create_dir_all(&root)?;
    let lock = if options.use_lock {
        match FolderLock::try_take(&root)? {
            Some(lock) => Some(lock),
            None => return Ok(Bind::Held),
        }
    } else {
        None
    };
    let db = match Db::open(&root) {
        Ok(db) => db,
        Err(OpenError::Missing(_)) => Db::create(&root).map_err(StartError::Open)?,
        Err(e) => return Err(StartError::Open(e)),
    };
    if lock.is_some() {
        crate::screens::upload::recover(&db)?;
        // Records stored before ingest masked credentials (#129) are masked once, in
        // place, with the copies of their text memory and promises keep, before anything
        // reads them (#147).
        let pass =
            ingest::credentials::mask_stored_once(&db, options.clock.now(), |snapshots, mask| {
                memory::mask_lines(&db, snapshots, mask).map_err(|e| e.to_string())?;
                commitments::mask_sentences(&db, snapshots, mask).map_err(|e| e.to_string())?;
                Ok(())
            })
            .map_err(|e| StartError::Store(e.to_string()))?;
        for (path, why) in pass.iter().flat_map(|p| &p.left) {
            eprintln!(
                "{} was not masked, and may hold a credential: {why}",
                path.display()
            );
        }
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let token = token::new()?;

    JobTable::new(&db).resume()?;
    let scheduler = Scheduler::new(jobs);
    scheduler.start(&db, options.clock.now())?;
    // #276: a `revise` paused because the packs did not load together runs again, once.
    learn::job::rerun_revise_paused_on_packs(&db, options.clock.now())?;

    Ok(Bind::Bound(Box::new(Bound {
        root,
        version: options.version,
        build: options.build,
        routes,
        scheduler,
        clock: options.clock,
        tick: options.tick,
        record_pid: options.record_pid,
        lock,
        db,
        listener,
        token,
    })))
}

impl Bound {
    /// Write `server.json`, readable only by you, and start serving.
    pub fn publish(self) -> Result<Running, StartError> {
        settings::ensure_file(&self.root)?;
        let live = Live::read(&self.root);
        let port = self.listener.local_addr()?.port();
        let info = ServerFile {
            port,
            url: format!("http://127.0.0.1:{port}/"),
            token: self.token,
            version: self.version,
            build: self.build,
            schema: Some(store::SCHEMA_VERSION),
        };
        let mut json = serde_json::to_value(&info).expect("a server file is JSON");
        if let Some(pid) = self.record_pid {
            json["pid"] = pid.into();
        }
        folder::write_server_file(&self.root, &json)?;

        let (stop, _) = watch::channel(Stop::Run);
        let shared = Shared(Arc::new(Inner {
            gets: self.routes.gets(),
            root: self.root,
            info: info.clone(),
            db: self.db,
            events: Events::default(),
            handoffs: Default::default(),
            settings: RwLock::new(live),
            clock: self.clock,
            scheduler: self.scheduler,
            stop,
        }));
        let app = self
            .routes
            .router()
            .fallback(routes::not_found)
            .layer(middleware::from_fn_with_state(shared.clone(), guard::check))
            .with_state(shared.clone());

        let stopped = Arc::new(AtomicBool::new(false));
        let thread = {
            let shared = shared.clone();
            let stopped = stopped.clone();
            let listener = self.listener;
            let lock = self.lock;
            let tick = self.tick;
            thread::Builder::new()
                .name("rehearsal-server".into())
                .spawn(move || serve(shared, app, listener, lock, tick, stopped))?
        };
        Ok(Running {
            info,
            shared,
            stopped,
            thread: Some(thread),
        })
    }
}

/// How the server is asked to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Run,
    /// Answer what is in flight, remove `server.json`, then let go of the lock.
    Graceful,
    /// End now, as a killed process would: no clean-up.
    Crash,
}

/// The server's whole life, on its own thread: serve until asked to stop, then stop the
/// scheduler, clean up and let go of the lock, in that order.
fn serve(
    shared: Shared,
    app: axum::Router,
    listener: TcpListener,
    lock: Option<FolderLock>,
    tick: Duration,
    stopped: Arc<AtomicBool>,
) {
    let (tick_stop, tick_wait) = mpsc::channel::<()>();
    let ticker = {
        let shared = shared.clone();
        thread::Builder::new()
            .name("rehearsal-ticker".into())
            .spawn(move || ticker(shared, tick_wait, tick))
            .expect("a thread for the scheduler")
    };

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime for the server");
    let mut asked = shared.0.stop.subscribe();
    runtime.block_on(async {
        let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
            return;
        };
        let graceful = shared.stopping();
        let crashed = async move {
            let _ = asked.wait_for(|stop| *stop == Stop::Crash).await;
        };
        let serving = axum::serve(listener, app).with_graceful_shutdown(graceful);
        let mut serving = std::pin::pin!(serving.into_future());
        tokio::select! {
            _ = &mut serving => {}
            _ = crashed => {}
            // A client that will not let go does not keep the server alive.
            _ = async {
                shared.stopping().await;
                tokio::time::sleep(Duration::from_secs(5)).await;
            } => {}
        }
    });

    drop(tick_stop);
    let _ = ticker.join();
    runtime.shutdown_background();
    let crashed = *shared.0.stop.borrow() == Stop::Crash;
    if !crashed {
        folder::remove_server_file_of(shared.root(), &shared.info().token);
    }
    drop(lock);
    stopped.store(true, Ordering::SeqCst);
}

/// Each tick: read settings if the file changed, then run each due job once. The lock is
/// held until this ends, so once the server is asked to stop no other job starts.
fn ticker(shared: Shared, stop: mpsc::Receiver<()>, tick: Duration) {
    loop {
        shared.check_settings();
        let now = shared.now();
        let ran = shared
            .scheduler()
            .run_due_until(shared.db(), now, &|| shared.is_stopping());
        match ran {
            Ok(ran) => {
                for ran in ran {
                    shared.events().publish("job", job_event(&ran));
                }
            }
            Err(e) => shared
                .events()
                .publish("error", serde_json::json!({ "error": e.0 })),
        }
        match stop.recv_timeout(tick) {
            Err(RecvTimeoutError::Timeout) => continue,
            _ => return,
        }
    }
}

fn job_event(ran: &Ran) -> serde_json::Value {
    match ran {
        Ran::Done { name } => serde_json::json!({ "name": name, "outcome": "done" }),
        Ran::Failed { name, fails, error } => serde_json::json!({
            "name": name, "outcome": "failed", "fails": fails, "error": error,
        }),
        Ran::Paused { name, error } => serde_json::json!({
            "name": name, "outcome": "paused", "error": error,
        }),
    }
}

/// A server that is serving.
pub struct Running {
    info: ServerFile,
    shared: Shared,
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    /// What `server.json` says.
    pub fn info(&self) -> &ServerFile {
        &self.info
    }

    /// The server's state, as route handlers see it.
    pub fn shared(&self) -> &Shared {
        &self.shared
    }

    /// Still serving: not stopped by `down`, and not crashed.
    pub fn is_running(&self) -> bool {
        !self.stopped.load(Ordering::SeqCst)
    }

    /// Wait until the server stops, as it does when `down` asks.
    pub fn wait(mut self) {
        self.join();
    }

    /// Stop as `down` would: answer what is in flight, remove `server.json`, let go of
    /// the lock.
    pub fn stop(mut self) {
        self.shared.0.stop.send_replace(Stop::Graceful);
        self.join();
    }

    /// End at once, as a killed process would: `server.json` stays behind, and the lock
    /// goes, as the operating system drops it when a process ends.
    pub fn crash(mut self) {
        self.shared.0.stop.send_if_modified(|stop| {
            let running = *stop == Stop::Run;
            if running {
                *stop = Stop::Crash;
            }
            running
        });
        self.join();
    }

    fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.shared.0.stop.send_if_modified(|stop| {
                let running = *stop == Stop::Run;
                if running {
                    *stop = Stop::Graceful;
                }
                running
            });
            self.join();
        }
    }
}

/// How long a changed `settings.toml` must read the same before the server takes it in.
/// An editor that saves in place empties the file and then writes it, so for a moment it
/// reads empty or half written. Taken in, that would read as all defaults and become the
/// last good settings.
const SETTLE: Duration = Duration::from_millis(200);

/// The settings in use, and what was last read.
struct Live {
    current: Settings,
    error: Option<String>,
    /// The file's bytes when last read; `None` when there was no file.
    read: Option<Vec<u8>>,
}

impl Live {
    fn read(root: &Path) -> Live {
        let bytes = fs::read(root.join(folder::SETTINGS_FILE)).ok();
        let mut live = Live {
            current: Settings::default(),
            error: None,
            read: None,
        };
        live.update(bytes);
        live
    }

    /// Take in the file's bytes. A file with an error keeps the settings in use.
    fn update(&mut self, bytes: Option<Vec<u8>>) {
        let parsed = match &bytes {
            None => Ok(Settings::default()),
            Some(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => settings::parse(text),
                Err(_) => Err("settings.toml is not UTF-8 text".to_owned()),
            },
        };
        match parsed {
            Ok(s) => {
                self.current = s;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
        self.read = bytes;
    }
}

/// The server's state, shared by every route handler and the scheduler. A later
/// package's handler takes it with `State<Shared>`.
#[derive(Clone)]
pub struct Shared(Arc<Inner>);

struct Inner {
    gets: Vec<&'static str>,
    root: PathBuf,
    info: ServerFile,
    db: Db,
    events: Events,
    handoffs: crate::situations::Handoffs,
    settings: RwLock<Live>,
    clock: Arc<dyn Clock>,
    scheduler: Scheduler,
    stop: watch::Sender<Stop>,
}

impl Shared {
    /// The data folder.
    pub fn root(&self) -> &Path {
        &self.0.root
    }

    pub fn info(&self) -> &ServerFile {
        &self.0.info
    }

    /// The path of every GET route this server serves, as its modules registered it.
    pub(crate) fn gets(&self) -> &[&'static str] {
        &self.0.gets
    }

    pub fn db(&self) -> &Db {
        &self.0.db
    }

    pub fn events(&self) -> &Events {
        &self.0.events
    }

    pub(crate) fn handoffs(&self) -> &crate::situations::Handoffs {
        &self.0.handoffs
    }

    pub fn now(&self) -> Time {
        self.0.clock.now()
    }

    /// The settings in use.
    pub fn settings(&self) -> Settings {
        self.live().current.clone()
    }

    pub(crate) fn scheduler(&self) -> &Scheduler {
        &self.0.scheduler
    }

    pub(crate) fn settings_report(&self) -> (serde_json::Value, Option<String>) {
        let live = self.live();
        (
            serde_json::to_value(&live.current).unwrap_or_default(),
            live.error.clone(),
        )
    }

    fn live(&self) -> std::sync::RwLockReadGuard<'_, Live> {
        self.0
            .settings
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Read `settings.toml` again if it changed, and say so on the event stream. A change
    /// is taken in once two reads [`SETTLE`] apart agree; until then the next tick looks
    /// again.
    fn check_settings(&self) {
        let path = self.root().join(folder::SETTINGS_FILE);
        let bytes = fs::read(&path).ok();
        if self.live().read == bytes {
            return;
        }
        thread::sleep(SETTLE);
        if fs::read(&path).ok() != bytes {
            return;
        }
        let error = {
            let mut live = self
                .0
                .settings
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            live.update(bytes);
            live.error.clone()
        };
        self.events()
            .publish("settings", serde_json::json!({ "error": error }));
    }

    /// Ask the server to stop, as `POST /shutdown` does.
    pub(crate) fn request_stop(&self) {
        self.0.stop.send_if_modified(|stop| {
            let running = *stop == Stop::Run;
            if running {
                *stop = Stop::Graceful;
            }
            running
        });
    }

    /// The server has been asked to stop, however it was asked.
    fn is_stopping(&self) -> bool {
        *self.0.stop.borrow() != Stop::Run
    }

    /// Resolves once the server is asked to stop, however it is asked.
    pub(crate) fn stopping(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut asked = self.0.stop.subscribe();
        async move {
            let _ = asked.wait_for(|stop| *stop != Stop::Run).await;
        }
    }
}
