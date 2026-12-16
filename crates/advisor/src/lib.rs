//! What the app advises from runs (design §05 "How the engine plays one run", §08
//! "Simulation job" and the "Runs and recommendations" defaults).
//!
//! - [`runs`]: run sets (package 4.1). A choice played forward 40 times, more until the
//!   top pair separates at 99% or every score matches, up to 200; 80% share intervals;
//!   every choice shrunk toward one anchor by the same weight; paths clustered after the
//!   fact; sensitivity runs; a failed run retried once on its seed and then shown in a
//!   "failed" share; a job out of budget paused as "needs budget".
//! - [`triggers`] and [`situations`]: situations and choices, and a pick only when earned
//!   (package 4.2). Triggers run on every sync and raise one open situation per trigger
//!   and subject; each gets 2 to 4 choices, "do nothing" and "ask for information first"
//!   always among them, played as a run set; a gate decides whether a pick is shown; the
//!   choice you take commits its forecasts, and each situation's nudge forecast is
//!   scored once.
//! - [`rehearse`]: practise the conversation (package 4.3). A draft to one person, one
//!   turn at a time, with notes on its wording and the timing the timing layer permits;
//!   a simulated reply and the spread of twenty only through a current fidelity pass,
//!   asked before sampling and again before anything is returned.
//! - [`delivery`]: check-ins and delivery (package 4.6). What reaches you, when, and what
//!   comes back to ask: check-ins that read the clock, one question with fixed answers
//!   when no record can show a result, a daily limit of new situations, batches at set
//!   times, nothing delivered after its date, and links between action items and
//!   situations.
//! - [`futures`]: named futures that differ in kind (issue 258). A pack or you name up to
//!   three for a kind, each a short list of changes its pack already allows; Compare
//!   plays the same choices under each only when asked, and says whether the lead holds.
//! - [`status_note`]: a draft status note of the week, for someone else (issue 137): what
//!   landed, what waits and on whom, what you decided and what is next, grouped by
//!   project, each line citing its record. You edit and copy it; nothing is sent.
//!
//! Results are worded as shares of runs, never as chances. Nothing here sends anything:
//! a voice reply is text in a run, and a run is never a message.

#![forbid(unsafe_code)]

pub mod delivery;
pub mod futures;
pub mod rehearse;
pub mod runs;
pub mod situations;
pub mod status_note;
pub mod triggers;
