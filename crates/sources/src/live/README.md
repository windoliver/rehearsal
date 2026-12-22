# Connecting a live source

In **Sources**, choose a source type, then **Add a source**. Use a separate
name for each account and container. Choose the narrowest scope you need.
The server applies your allow and block rules before storing records. A
provider can return a wider page than the records that pass those rules.

Work sources start off. Choose **Local only** or the endpoint your employer
approved in `endpoints.work`, then use **Turn on** when ready. Marking a source
sensitive blocks agent hand-off. To sign in again, use the same name, account
and container. Reconnecting preserves existing scope rules.

The server writes one private `live-*.json` file per connection in the data
folder (mode 0600 on Unix). It can contain tokens, client secrets and access
URLs in plaintext. Keep that folder and its backups private.

## Direct connections

| Source | What to supply |
| --- | --- |
| Gmail or Google Calendar | Your own Cloud project's desktop OAuth client ID and secret. Enable the corresponding API. Use `primary` for your main calendar. |
| Outlook, Microsoft Calendar or Teams | An Entra public client with a loopback redirect and delegated permission for that source. Choose a mail folder, calendar or chat ID. |
| Slack | A user token from your workspace's internal app with only the read scopes `channels:history`, `groups:history`, `im:history`, `mpim:history`, `im:read` and `search:read`. Enter your user ID, then one channel ID, `direct` for your direct messages, or `mentions` for the messages that mention you. |
| iMessage | On macOS give Rehearsal Full Disk Access. The reader opens `~/Library/Messages/chat.db` read-only and imports rows with a text body. It skips attachment-only and attributed-body-only rows. |
| SimpleFIN | A read-only access URL from SimpleFIN Bridge. The first request covers 60 days. Subsequent reads are at least an hour apart after a successful sync. |
| Coding-agent sessions | The full path of one project folder. The reader looks for the Claude Code logs under `~/.claude/projects` and the Codex logs under `~/.codex/sessions` for that folder and the folders inside it. It keeps what you typed, and of the agent only the question a session waits on, asked in its closing message or through its question tool. Credentials are masked. No other text of the agent, no other tool call and no tool output is kept. A session whose last turn is its question to you is listed under **You owe** until you answer it in the session. The logs do not show a permission prompt: it looks like a tool still running, so one waiting is not listed. It is a work source, so it starts off. |
| MCP | The Streamable HTTP endpoint and optional bearer token of a trusted server. Select one of the listed tools. It must accept empty arguments and advertise read-only access. Results become untrusted documents. |

Slack reads the replies in each thread. A reply belongs to the thread of the
message it answers; any other message in a channel starts its own thread, and a
direct message is one conversation. A message is to the other person in a
direct message, to the people it mentions in a channel, and to nobody
otherwise. Each later read looks back seven days for threads with new
replies. `direct` and `mentions` start 30 days back, and `mentions` also reads
the rest of each mention's thread.

Gmail starts with up to 50 messages. Later polls check for new changes
before reading another page of older mail. A busy poll can defer backfill.
For a large mailbox, use the Takeout importer to load history sooner.

Microsoft Calendar's list does not say which sittings of a repeating meeting
were cancelled or moved. Each sync sends one more request for each daily or
weekly meeting that has not ended.

Google and Microsoft sign-in opens a provider page. The single-use callback
listens on 127.0.0.1 for five minutes. Return to **Sources** to check the
result. If a grant expires and cannot be refreshed, reconnect from **Add a
source**.

### WhatsApp bridge

An unofficial bridge risks an account ban. This option requires explicit
consent and a bridge you run separately. Enter its base URL (HTTPS or
loopback HTTP), a chat ID and an optional read token. Rehearsal only requests
`GET /messages?cursor=<last cursor>&chat=<chat ID>`. The first cursor is empty.
Return a nonempty cursor and a JSON array of messages with stable IDs and
timestamps in Unix seconds.

```json
{
  "cursor": "42",
  "messages": [
    {"id":"42","chat":"example","sender":"ann","timestamp":1767225600,"text":"Lunch at noon?"}
  ]
}
```

## Agent hand-off

An agent can start `rehearsal mcp` over stdio, read `get_scope`, and send
normalized records to `ingest_records`. Use the returned source, account ID
and cursor. The server checks each hand-in against the current scope.
For a one-off document, `ingest_file` takes a file name and base64 data,
a text note or a public HTTP(S) link. Links must return UTF-8 directly,
without a redirect, in at most 16 MiB.

For **Sync now**, first install the Rehearsal sync skill and plugin (package
6.3), sign in to Claude Code and approve the selected read connector there.
The app runs `claude -p "/rehearsal:sync"` for each eligible hand-off source.
Each source reads with one Claude account, which you choose in the form: the
usual one, or the other one you signed in to from the Claude panel. The plugin
and the connector have to be on that account. **Sources** shows it beside the
source, and changing the panel's account does not change it. When that account
is signed out, or another one is signed in in its place, nothing is read and
the source says so. To use another account, reconnect the source and choose it.
Each attempt uses your Claude plan and counts toward the limit of one
attempt per source every 30 minutes, including across restarts.

For a Gmail you connected on claude.ai, choose **Gmail · connected on
claude.ai** as the agent read tool. The hand-off may search threads and read
threads and messages. It refuses the connector's other tools, such as those
that send, draft, label or delete, even when your Claude Code settings allow
them. It waits up to 20 seconds for the connector and the plugin before it
sends anything. When one is missing on that account, the source says which.
On a company's Claude account, an owner can make a connector's tool ask every
time. Nobody is there to answer a hand-off, so Claude Code refuses that tool.

Scheduled hand-off starts disabled. Use `rehearsal set handoff.unattended on`
to enable it and `rehearsal set handoff.unattended off` to disable it.
