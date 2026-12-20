//! The `rehearsal` binary's parts: the three registries' lists ([`modules`]) and the
//! server shell's commands ([`shell`]: `up`, `down`, `status`, `set`), and the commands
//! of records in ([`records`]: `sync`, `add`, `ingest --stdin`, `scope`), and the
//! Ledger in the terminal ([`ledger`]), choices played forward ([`simulate`]), action
//! items in the terminal ([`items`]), the check-in questions ([`answer`]), and a draft
//! status note of the week for someone else ([`note`]). `update` installs a newer release.

#![forbid(unsafe_code)]

pub mod allow;
pub mod answer;
pub mod inbox;
pub mod intake;
pub mod items;
pub mod ledger;
mod map;
pub mod mcp;
mod methods;
mod missing;
pub mod modules;
pub mod note;
pub mod packs;
pub mod privacy;
pub mod recommend;
pub mod records;
pub mod rehearse;
pub mod retention;
mod rounds;
pub mod service;
mod session;
pub mod shell;
pub mod simulate;
mod update;
mod voice;
mod watch;
