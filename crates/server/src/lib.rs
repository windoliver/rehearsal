//! The process that owns the data folder (design §11, package 1.4). Safe to start from
//! several sessions at once: one server per data folder.
//!
//! - [`folder`]: the lock, `server.json` and `settings.toml`. An exclusive
//!   operating-system lock on the data folder, held for the server's whole life.
//! - [`bind`] and [`Bound::publish`]: take the lock, bind 127.0.0.1 on a free port, put
//!   in-flight jobs back in the queue, write `{port, url, token, version}` to a file only
//!   you can read, and serve. [`Running`] is the server while it serves.
//! - Every HTTP call carries the token, and the Host and Origin headers are checked
//!   (`guard`). [`core_routes`]: `/health`, `/status`, `/shutdown` and the event stream
//!   `/events` ([`events`]).
//! - [`down`]: ask the server to stop over its own port, with the token. Nothing is
//!   signalled by process id, name or port. A `server.json` with no lock behind it is
//!   stale and is deleted.
//! - [`status`]: whether a server runs, its URL and version, the queue and any paused
//!   job. [`settings`]: `settings.toml`, read at start and whenever it changes.
//! - Registries: [`Routes`] here, [`commands::Commands`] for the CLI, and
//!   [`schedule::Jobs`] for scheduled jobs. Each is a list a package adds one module to;
//!   a name registered twice fails at start, and the message names both modules.
//! - [`client`]: how `up`, `down` and `status` reach a running server.
//! - [`ingest_routes`]: the routes of package 2.1 that `sync`, `add`, `ingest --stdin`
//!   and `scope` call.
//! - [`wire`], [`views`] and [`screens`] (package 2.4): scoring wired into a sync and a
//!   scheduled settle, the Ledger and Sources view models, and the screens built into
//!   the binary with the routes they read.
//! - [`fidelity_routes`] (package 3.5): the fidelity gate on each person, as learn's one
//!   function decides it.
//! - [`remember`] (issue #56): memory wired into the loop. Committed episodes reach
//!   memory's write path once, forecasts record the beliefs a model says it used, and
//!   settled rows and corrections step those beliefs.
//! - [`simulate`] (package 4.1): the routes `rehearsal simulate` calls, and the scheduled
//!   job that picks up run sets left waiting.
//! - [`rehearse`] (package 4.3): the routes `rehearsal rehearse` and the Rehearse screen
//!   call.
//! - [`confirmed_draft`] (issue 232): the routes that confirm a draft on the Rehearse
//!   screen, and the one that gives it to your agent.
//! - [`status_note`] (issue 137): the route `rehearsal note` calls, a draft status note
//!   of the week for someone else.
//! - [`map`] (issue 172): the one model of every entity, link and group, whatever pack it
//!   comes from. World draws it and the card takes its part of it.
//! - [`agent`]: the Claude panel. One Claude Code session on this computer, run headless
//!   by the server (`claude -p` with stream-json, resumed by id), whose chat window is
//!   the page. A tool that needs permission asks on the page through `approve` on
//!   `rehearsal mcp`, and a yes a tool asks you (MCP elicitation) shows there as well.

#![forbid(unsafe_code)]

pub mod agent;
pub mod asks;
pub mod client;
pub mod code_routes;
pub mod commands;
pub mod commitments_routes;
pub mod confirmed_draft;
pub mod context_items;
pub mod decision;
pub mod delivery;
mod down;
pub mod drafting;
pub mod events;
pub mod fidelity_routes;
pub mod folder;
pub mod futures;
mod guard;
pub mod guesses;
pub mod inbox_routes;
pub mod ingest_routes;
pub mod intake_routes;
pub mod judge_routes;
pub mod map;
pub mod map_routes;
pub mod money;
pub mod pack_routes;
pub mod privacy_routes;
pub mod rehearse;
pub mod remember;
pub mod rounds;
mod routes;
mod run;
pub mod screens;
pub mod settings;
pub mod simulate;
pub mod situations;
pub mod status;
pub mod status_note;
mod token;
pub mod touches;
pub mod views;
pub mod voice_routes;
pub mod wire;

pub use down::{Down, DownError, down, stop};
#[cfg(feature = "first-wording")]
pub use down::{FirstWording, down_as_first_worded};
pub use folder::ServerFile;
pub use routes::{Route, RouteModule, Routes, core_routes};
pub use run::{Bind, Bound, Options, Running, Shared, StartError, bind};
pub use status::Status;
pub mod live;
pub mod local_model;
pub mod mcp;
