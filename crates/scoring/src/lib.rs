//! The feedback loop (design §07 "One prediction, start to finish", steps 1 to 4; §08
//! "Forecast" and the "Forecasts" defaults; package 2.2): a forecast is written when you
//! send, and scored when the reply or the silence is in.
//!
//! - [`Scoring::open`]: the shadow forecaster. A record you send to a modelled entity, or
//!   a dated event a pack declares, opens the questions its [`OpenRule`]s name. The
//!   forecast sees only records dated before the stimulus and stored by its commit. A
//!   record that arrives late or is backfilled opens forecasts in the backtest ledger
//!   only. Never on the reply.
//! - [`calendar`]: reply windows in working time, the recipient's or yours.
//! - [`observe`]: the reply observer and who a record is from; carriers.
//! - [`Scoring::settle`]: the kernel's settle with this crate's observers and the three
//!   [`baselines`]. Silence settles only once every carrier is read past the due time;
//!   after the grace it is void, "not observable"; late evidence adds a correction row.
//! - [`calibrate`]: the calibration map per question template under its set-up, once 50
//!   forecasts are scored, and the display threshold from adaptive conformal coverage.
//! - [`Logs`]: both logs read once for a sync and kept up as it stores, so a large mailbox
//!   does not read them again for each record.
//! - [`ledger`]: the views: forecasts, current resolutions after corrections, scores
//!   beside their three baselines, void rows with their reasons, track records per set-up.
//! - [`select`]: one active behaviour per governed thing, and tier badges 3 and 4.
//! - [`guesses`]: your own guesses, scored beside the forecasts they were paired with,
//!   and never written to the ledger (#257).
//!
//! This crate reads only the observed log and the ledger. Simulated and proposed events
//! are never evidence.

#![forbid(unsafe_code)]

pub mod baselines;
pub mod calendar;
pub mod calibrate;
pub mod guesses;
pub mod ledger;
mod logs;
pub mod observe;
pub mod own;
pub mod select;
mod settle;
mod shadow;
mod wording;

pub use logs::Logs;
pub use shadow::{Engine, OpenRule, Opened, Predictor, Scoring, Seen};
#[cfg(feature = "first-wording")]
pub use wording::FirstWording;
