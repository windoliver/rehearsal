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

**Ask from the page.** With [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) installed and signed in, **Claude** in the app's sidebar opens one Claude Code session beside the screens. It knows which screen you have open. A tool that needs your permission, and a yes Rehearsal asks you, such as reading one person's messages from a source, wait on the page for your answer. Rehearsal's own tools that only read run without asking. On a mail, chat or calendar tool that only reads, one yes can cover that tool until the reply ends. A permission nobody answers in ten minutes is a no, and the page offers to ask again. On Rehearse, **Ask Claude** puts the message you answer, what your records hold about it and your draft into Claude's message box. Nothing goes to Claude until you press **Send**.

[Install guide](docs/install.md) · [Commands](integrations/README.md#commands) · [Import and extend](docs/import-and-extend.md) · [Apache 2.0](LICENSE)
