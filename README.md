# Rehearsal

**Big decisions should happen twice.** Try a few options on your computer. See what the evidence supports, change an assumption, then check what actually happened.

[![The Last Ark. The queen has ten minutes to try three ways of asking her captain for help. Watch the full film with sound.](docs/media/last-ark/film.webp)](docs/media/last-ark/film.mp4?raw=1)

[The Last Ark with sound · 64s](docs/media/last-ark/film.mp4?raw=1) · [Try the 30 plans](docs/media/last-ark/README.md) · [Watch 24 app demos](docs/media/demos/README.md)

## Quickstart

**No Rust compiler, Node.js, or repository checkout required.** [Download the app](https://github.com/windoliver/rehearsal/releases/latest) for macOS (Apple silicon or Intel) or Linux (x86-64 or ARM64, glibc 2.35+).

Paste this into **Claude Code** or **Codex**.

```text
Install the prebuilt Rehearsal app following the agent instructions in
https://github.com/windoliver/rehearsal/blob/main/docs/install.md
Open it in my browser. Help me connect my mail, chat and calendar, build what it knows from them, then compare my first decision. Ask before importing anything.
```

**Prefer the terminal?** Run these commands and open the link in your browser. Keep the link and recovery phrase private.

```sh
curl -fsSL https://raw.githubusercontent.com/windoliver/rehearsal/main/install.sh | sh
~/.local/bin/rehearsal up
```

**Want the guided setup?** Connecting your sources and building what the app knows from them needs features added after v0.1.0. So do **Watch comparison** and the Ledger replays in the videos. Until the next release, [build from source](docs/getting-started.md#build-tools): open this repository in Claude Code and send `/rehearsal`, or in Codex and send `$rehearsal`.

[Install guide](docs/install.md) · [Commands](integrations/README.md#commands) · [Import and extend](docs/import-and-extend.md) · [Apache 2.0](LICENSE)
