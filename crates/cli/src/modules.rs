//! The three registries (design §15): HTTP routes, CLI commands and scheduled jobs. Each
//! is a list a package adds one module to. A package adds its own line here and edits no
//! one else's module. A name registered twice fails at start, and the message names both
//! modules.

use schedule::JobModule;
use server::RouteModule;
use server::commands::CommandModule;
use server::context_items::ContextItems;

/// #67: 3.4 passes this to its Entity and context routes. 4.4 registers its own
/// reader here with `ContextItems::Registered`, whichever package lands first.
/// 4.4 · commitments: what you owe an entity and what it owes you.
pub const CONTEXT_ITEMS: ContextItems = ContextItems::Registered(crate::items::context_items);

/// Every HTTP route module.
pub fn routes() -> Vec<RouteModule> {
    vec![
        // 1.4 · server shell: /health, /status, /shutdown, /events.
        server::core_routes(),
        server::live::routes(),
        server::mcp::routes::<server::local_model::Local>(),
        // 2.1 · records in: /sync, /ingest, /add, /scope. 2.4 wires in scoring.
        server::ingest_routes::routes::<server::live::Live>(),
        // 2.4 · screens: every screen's page, /view/ledger, /view/sources,
        // /export/ledger.csv, /settings.toml, /drop.
        server::screens::routes::<server::live::Live>(),
        // 3.3 · people pack: the judge's spot checks, /judge/checks.
        server::judge_routes::routes(),
        // 3.4 · World, Entity card and the shared context reply.
        server::intake_routes::routes_with::<server::local_model::Records>(CONTEXT_ITEMS),
        // #173 · questions of the map: /map/{question} for the CLI and the agent tools,
        // /view/map for the screen.
        server::map_routes::routes(),
        server::pack_routes::routes(),
        // 3.5 · fidelity gate: /fidelity, /fidelity/{person}.
        server::fidelity_routes::routes::<server::local_model::Local>(),
        // 4.1 · game master: /simulate, /simulate/{job}, /simulate/{job}/resume.
        server::simulate::routes::<server::live::Live>(),
        // 4.4 · commitments: /items, and confirm, dismiss and correct an item.
        server::commitments_routes::routes(),
        // 4.2 · situations: /recommend, /situations, take, dismiss, weights, plan,
        // /triggers.
        server::situations::routes::<server::live::Live>(),
        // 4.3 · rehearsal: /rehearse, a rehearsal's turns, forks, variations and re-runs,
        // and /rehearse/ask. Without a local model and a current pass, a rehearsal
        // is practice.
        server::rehearse::routes::<server::live::Live, server::local_model::Local>(),
        // #232 · a draft you confirmed: /rehearse/goes, confirm and withdraw for the page,
        // /rehearse/confirmed/{situation} for your agent.
        server::confirmed_draft::routes(),
        // 4.6 · check-ins and delivery: /delivery, /checkins, answer a check-in.
        server::delivery::routes(),
        // #137 · status note: /status-note, a draft of the week for someone else.
        server::status_note::routes(),
        // 4.5 · decision screens and the method library.
        server::decision::routes_with::<server::local_model::Local, server::local_model::Local>(),
        // #300 · what a decision is missing for the CLI and the agent tools: /missing,
        // /missing/{situation}, and a hand-in that names an entry, /missing/entry/{entry}.
        server::decision::missing_routes::<server::local_model::Local>(),
        // 5.2 · money pack: the money view on Compare, /view/compare/{situation}/money.
        server::money::routes(),
        // #257 · your own guess first: the Ledger's switch, /ledger/guesses, and a guess
        // saved before Compare shows the shares, /situations/{id}/guess.
        server::guesses::routes(),
        // #256 · who else a choice touches: /view/compare/{situation}/touches for Compare,
        // /situations/{situation}/touches for the CLI and the agent tools.
        server::touches::routes(),
        // #258 · futures that differ in kind: /view/compare/{situation}/futures for
        // Compare, name or remove one of yours, and play a decision's choices under them.
        server::futures::routes::<server::local_model::Local>(),
        // A few rounds on Compare: /view/compare/{situation}/rounds, what came back after
        // each move and each next move played from there, and /situations/{situation}/rounds
        // for the CLI and the agent tools. Information only.
        server::rounds::routes::<server::local_model::Local>(),
        // The page's Claude panel: /view/agent and /agent/*, one headless Claude Code
        // session whose chat window is the page, and the approvals it waits on.
        server::agent::routes(),
        // 6.2 · code packs: /pack/review and /pack/allow, which `pack allow` calls.
        server::code_routes::routes(),
        // 6.2 · the inbox: /inbox, a file, a path, a link or text in, and your answers.
        server::inbox_routes::routes(),
        // 6.3 · privacy: forget, purge, export, snapshot and wipe, each erasure asked
        // twice, from the CLI and from Sources · Where data lives.
        server::privacy_routes::routes(),
        // #133 · your own card: /voice, and edit or remove a line.
        server::voice_routes::routes(),
        // #269 · set up a local model from Sources: /local-model, find a running server,
        // save the opt-ins, turn it off.
        server::local_model::setup::routes(),
    ]
}

/// Every CLI command module.
pub fn commands() -> Vec<CommandModule> {
    vec![
        // 1.4 · server shell: up, down, status, set.
        crate::shell::module(),
        // Updates: update.
        crate::update::module(),
        crate::mcp::module(),
        // 2.1 · records in: sync, add, ingest --stdin, scope.
        crate::records::module(),
        crate::session::module(),
        crate::watch::module(),
        crate::retention::module(),
        // 2.4 · screens: ledger.
        crate::ledger::module(),
        // 3.4 · intake and context.
        crate::intake::module(),
        // #173 · questions of the map: map.
        crate::map::module(),
        crate::methods::module(),
        crate::packs::module(),
        // 4.1 · game master: simulate.
        crate::simulate::module(),
        // 4.4 · commitments: items.
        crate::items::module(),
        // 4.2 · situations: recommend, take, dismiss.
        crate::recommend::module(),
        // 4.3 · rehearsal: rehearse.
        crate::rehearse::module(),
        // 4.6 · check-ins and delivery: answer.
        crate::answer::module(),
        // #137 · status note: note.
        crate::note::module(),
        // #300 · what a decision is missing: missing.
        crate::missing::module(),
        // A few rounds of a comparison, as Compare shows them: rounds.
        crate::rounds::module(),
        // 6.2 · the inbox: audio install. `add` takes links and text through the inbox.
        crate::inbox::module(),
        // 6.3 · privacy and packaging: forget, purge, export, snapshot, wipe; service
        // install.
        crate::privacy::module(),
        crate::service::module(),
        // #133 · your own card: voice, voice edit, voice remove.
        crate::voice::module(),
    ]
}

/// Every scheduled job module.
pub fn jobs() -> Vec<JobModule> {
    vec![
        // 1.4 · server shell: the daily snapshot.
        schedule::snapshot::module(),
        // 2.1 · records in: sync every 30 minutes. 2.4 wires in scoring.
        ingest::job::module::<server::live::Live>(),
        server::live::handoff::jobs(),
        // #127 · asks: a model reads for an ask the messages the rule found none in, when
        // local-model.json allows records; before the pass, which writes the people events.
        server::asks::jobs::<server::local_model::Records>(),
        // #184 · drafts of the things your records name, when local-model.json allows records.
        server::drafting::jobs::<server::local_model::Records>(),
        // 4.2 · situations: the triggers run right after every sync, before settle.
        server::situations::jobs(),
        // 2.4 · scoring: settle every 30 minutes.
        server::wire::jobs::<server::live::Live>(),
        // #56 · memory wired in: committed episodes reach memory once; cited beliefs are
        // stepped after scoring's settle. Extraction requires record access in local-model.json.
        server::remember::jobs::<server::local_model::Records>(),
        // 3.1 · memory: consolidate when due, rebuild and compare cards monthly.
        memory::job::module(),
        // 3.2 · learn: refit, calibrate and propose weekly; revise every 30 minutes.
        learn::job::module::<learn::job::Packs>(),
        // 3.5 · fidelity gate: the test the app runs first, every 30 minutes.
        learn::fidelity::job::module::<server::local_model::Local>(),
        // 4.1 · game master: run sets left waiting, every 30 minutes.
        server::simulate::jobs(),
        // 4.4 · commitments: the daily review of action items.
        commitments::job::module(),
        // 4.6 · check-ins and delivery: items linked to situations, check-ins, and a
        // batch at each batch time, every 5 minutes after settle.
        server::delivery::jobs::<server::delivery::Desktop>(),
        // 6.2 · the inbox: sweep inbox/, transcribe waiting recordings and discard
        // proposals 30 days old, every 30 minutes in the sync stage.
        ingest::inbox::sweep::module::<server::inbox_routes::Live>(),
        // 6.3 · privacy: each source's retention period, daily.
        server::privacy_routes::jobs(),
    ]
}
