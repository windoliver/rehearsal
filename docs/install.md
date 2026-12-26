# Install Rehearsal

One command installs one file. You don't need Rust, Node.js or a copy of this repository.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/windoliver/rehearsal/main/install.sh | sh
```

The [script](../install.sh) downloads the release for your machine, checks it against the [hash pinned in this repository](../integrations/claude/release.pins) and puts `rehearsal` in `~/.local/bin`. A download that doesn't match is never run. If that folder isn't on your `PATH`, the script prints the line to add. Set `REHEARSAL_INSTALL_DIR` to use another folder.

| System | Released binary |
|---|---|
| macOS on Apple silicon | Yes |
| macOS on Intel | Yes |
| Linux on x86-64 or ARM64 | Yes, with glibc 2.35 or later, such as Ubuntu 22.04 or Debian 12 |
| Windows | No |

On any other system, [build from source](getting-started.md#build-tools).

## For agents

Use these steps when someone asks you to install Rehearsal for them.

1. Run the [install command](#install). If it says no hash is pinned, there is no release for this machine yet. Offer to [build from source](getting-started.md#build-tools).
2. Check it.

   ```sh
   ~/.local/bin/rehearsal --version
   ```

3. Start it and open the browser. `--open` hands the private sign-in link to the browser and never prints it.

   ```sh
   ~/.local/bin/rehearsal up --open
   ```

   If it says it is waiting for the key, a system dialog asks the person whether `rehearsal` may use it. Tell them to choose **Always Allow**. Don't answer it for them.

4. Check the server with `~/.local/bin/rehearsal status`.
5. Tell the person two things. Their data is in `~/Rehearsal`, or in `~/.rehearsal` when `~/Rehearsal` is a git checkout. Today shows their recovery phrase once: they write it down and press **I wrote it down**. Don't read the phrase from the page or ask for it.
6. Run `~/.local/bin/rehearsal scope --json`. If a source there already allows someone, setup was done before: follow [A return visit](../integrations/claude/skills/start/SKILL.md#a-return-visit) instead. It asks nothing about sources, people or dates, and asks once before it saves what is new. Otherwise go on to the setup in this chat: sources first, then people and projects, then a first decision. With the [plugin](../integrations/README.md#the-plugin-and-the-codex-skills), that is `/rehearsal:start` in Claude Code or `$rehearsal-start` in Codex. It asks one question at a time and says which of your connectors it can read and which are missing. It brings in the people or channels you pick, saves the people and projects they name, and shows what it now knows. Then it compares two choices for a decision and offers to rehearse the conversation. Reading a source and saving a person each wait for the person's own yes, which the app asks for in your prompt.

Starting at login and deleting data each need their own request.

## Start

```sh
rehearsal up
```

Open the link after **Open the screens** in your browser. It signs you in, so keep it out of chats and logs. Closing the tab leaves the server running.

- **Save the recovery phrase.** The first `rehearsal up` in a terminal shows 24 words, once. If an agent started the app, Today shows them instead, until you press **I wrote it down**. If the key is lost from your system keychain, only those words open your data again.
- **Your data is in `~/Rehearsal`.** Set `REHEARSAL_HOME` to use another folder. If `~/Rehearsal` is a clone of this repository (on macOS, also `~/rehearsal`), the app uses `~/.rehearsal` instead.
- **On Linux without a system keychain**, [choose a key folder](getting-started.md#linux-without-a-system-keychain) before the first start.

| Command | What it does |
|---|---|
| `rehearsal up --open` | Starts the server and opens it in your browser, without printing the sign-in link |
| `rehearsal update` | Installs the newest release now and restarts the server. `up` does this by itself |
| `rehearsal status` | Shows whether the server is running |
| `rehearsal down` | Stops the server and keeps your data |
| `rehearsal service install` | Starts the server when you log in, and prints how to undo it |
| `rehearsal help` | Lists every command |

## Use it with your agent

- **Claude Code and Codex** can use the installed binary outside this repository. [Set up the plugin or the Codex skills](../integrations/README.md#the-plugin-and-the-codex-skills).
- **Try the examples without compiling.** Run `~/.local/bin/rehearsal --version` and download **Source code** from the [matching release tag](https://github.com/windoliver/rehearsal/releases). Unpack it and run `REHEARSAL_BIN="$HOME/.local/bin/rehearsal" ./start demo` in that folder. The `map`, `case`, `field` and `updates` examples work the same way. Files on `main` can require a newer binary. The calibration example and guided replays need the [build tools](getting-started.md#build-tools).

## Move to another computer

On the old computer, write everything to one encrypted file:

```sh
rehearsal export ~/rehearsal-data.rhx
```

Copy the file to the new computer, [install](#install) Rehearsal there and run this yourself in a terminal:

```sh
rehearsal restore ~/rehearsal-data.rhx
```

It asks for your recovery phrase, puts the data in an empty data folder, keeps the key in this computer's keychain and starts the server. The file opens only with that phrase. A folder that already holds data is never written over. Files you put in `inbox/` aren't in the export: copy them yourself.

## Update or remove

`rehearsal up`, in a terminal or with `--open`, installs a newer release by itself. It checks the download against the pinned hash, replaces this copy and starts the new one, which replaces the older server. A download that doesn't match leaves this copy running. `rehearsal update` does the same at any time. v0.1.0 doesn't update: run the [install command](#install) again, then `rehearsal up`.

- **On macOS, allow each new version to use your key.** After an update, macOS asks whether `rehearsal` may use the keychain item "Rehearsal data folder". Choose **Always Allow**, with your Mac password if it asks. `rehearsal up` says when it is waiting for that answer.
- **Your data is copied first when an update changes how it is kept.** The copy is in `snapshots/` in your data folder, and its name ends in `-before-update.db`. An older version can't open the folder after the change.
- **Looking for a release sends nothing about you.** `rehearsal up` reads the [list of releases](../integrations/claude/release.pins) from GitHub. Offline, the app starts without it. To stay on the version you have, put `export REHEARSAL_INSTALL_FROM=` in your shell profile: then it never looks.

To remove Rehearsal, undo `service install` if you used it. Run `rehearsal wipe` to delete your data and its key. It asks twice, and there is no way back. To keep your data, run `rehearsal down` instead. Then delete the binary.

```sh
rm ~/.local/bin/rehearsal
```

## Download by hand

Get the archive for your system from the [latest release](https://github.com/windoliver/rehearsal/releases/latest). With the [GitHub CLI](https://cli.github.com), check that this repository's release workflow built it. Then unpack it.

```sh
gh attestation verify rehearsal-*.tar.gz --repo windoliver/rehearsal
tar -xzf rehearsal-*.tar.gz
```

Without the GitHub CLI, compare the archive's hash with `SHA256SUMS` in the same release.

The macOS binary isn't notarized by Apple yet, so macOS blocks a copy that a browser downloaded. After the check above, clear the browser's mark. The install command doesn't need this step.

```sh
xattr -d com.apple.quarantine rehearsal
```
