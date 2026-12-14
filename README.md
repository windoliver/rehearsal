# Rehearsal

Compare your options before you act. Trace the evidence behind each choice, then check what actually happened.

**The Birthday Kite** · A birthday is two weeks away. Order the kite today or wait a week?

[![The Birthday Kite. Rewind a late delivery and compare two order dates across 120 simulated deliveries each.](docs/media/birthday-kite/birthday-kite.webp)](docs/media/birthday-kite/film.mp4?raw=1)

[Film with sound · 42s](docs/media/birthday-kite/film.mp4?raw=1) · [Watch the real app compare deliveries · 28s](docs/media/demos/order.md) · [All 14 demos](docs/media/demos/README.md)

## Install

Paste this into Claude Code or Codex. It needs no build tools and no copy of this repository.

```text
Install Rehearsal for me and open it. Follow "For agents" in https://github.com/windoliver/rehearsal/blob/main/docs/install.md
```

**No agent?** Run this on macOS or Linux, then `rehearsal up`. [Install guide](docs/install.md)

```sh
curl -fsSL https://raw.githubusercontent.com/windoliver/rehearsal/main/install.sh | sh
```

## Quickstart

To build from source and let your agent guide you, open this repository and enter **one command in your agent chat**.

| Claude Code | Codex |
|---|---|
| `/rehearsal` | `$rehearsal` |

Your agent opens the app and starts with [your words in this chat](docs/import-and-extend.md#start-with-one-source). You can also choose a saved agent chat, a Gmail, Outlook or Slack thread, a file, or **a sample**. You approve what gets imported.

Review the people, projects and links your agent drafts in **World**. [Open a card on the map](docs/media/demos/map.md) to see evidence, assumptions and what’s missing. Your agent suggests one [comparison](docs/media/demos/review.md) and explains when another source could help. Later, [check the result](docs/media/demos/calibration.md).

## Extend your world

**[Import and extend a world step by step](docs/import-and-extend.md)** · [Try it with sample data](docs/import-and-extend.md#add-a-second-station)

Use the same chat. The agent can turn your notes into a world file and preview it for you.

| Goal | Claude Code | Codex |
|---|---|---|
| Try the demo | `/rehearsal demo` | `$rehearsal demo` |
| Preview a world | `/rehearsal world world.json` | `$rehearsal world world.json` |
| Add context | `/rehearsal intake notes.txt` | `$rehearsal intake notes.txt` |
| Define a type | `/rehearsal kind Relay` | `$rehearsal kind Relay` |
| Add an entity | `/rehearsal entity North Relay as Relay` | `$rehearsal entity North Relay as Relay` |
| Connect two entities | `/rehearsal link North Relay to Cedar Ridge` | `$rehearsal link North Relay to Cedar Ridge` |
| Inspect the evidence | `/rehearsal context Cedar Ridge` | `$rehearsal context Cedar Ridge` |
| Test a [hypothesis](docs/media/demos/hypothesis.md) | `/rehearsal hypothesis Does a signal check help?` | `$rehearsal hypothesis Does a signal check help?` |
| Review a [method](docs/media/demos/field.md) | `/rehearsal method guide.txt` | `$rehearsal method guide.txt` |
| Run a comparison | `/rehearsal simulate Upload now or wait?` | `$rehearsal simulate Upload now or wait?` |

**In the app**, press **/** or tap the **/** beside Rehearsal. Try `/world`, `/compare`, `/ledger` or `/agent`. [More commands and terminal examples](integrations/README.md#commands)

[Walkthroughs](docs/getting-started.md) · [How to read results](docs/model-coverage.md) · [Setup help](docs/getting-started.md#build-tools) · [Apache 2.0](LICENSE)
