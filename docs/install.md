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

3. Start it and open the browser. `rehearsal up` prints a private sign-in link, so pass the link straight to the browser and never print it. On Linux, use `xdg-open` instead of `open`.

   ```sh
   open "$(~/.local/bin/rehearsal up | sed -n 's/^Open the screens: //p')"
   ```

4. Check the server with `~/.local/bin/rehearsal status`.
5. Tell the person two things. Their data is in `~/Rehearsal`. They should run `~/.local/bin/rehearsal up` once in their own terminal, because it shows their recovery phrase once. Don't run it in a terminal you can read.

Stop there. Importing a source, starting at login and deleting data each need their own request.

## Start

```sh
rehearsal up
```

Open the link after **Open the screens** in your browser. It signs you in, so keep it out of chats and logs. Closing the tab leaves the server running.

- **Save the recovery phrase.** The first `rehearsal up` shows 24 words, once. If the key is lost from your system keychain, only those words open your data again.
- **Your data is in `~/Rehearsal`.** Set `REHEARSAL_HOME` to use another folder. Do that if you cloned this repository to `~/Rehearsal` or, on macOS, `~/rehearsal`.
- **On Linux without a system keychain**, [choose a key folder](getting-started.md#linux-without-a-system-keychain) before the first start.

| Command | What it does |
|---|---|
| `rehearsal status` | Shows whether the server is running |
| `rehearsal down` | Stops the server and keeps your data |
| `rehearsal service install` | Starts the server when you log in, and prints how to undo it |
| `rehearsal help` | Lists every command |

## Use it with your agent

- **Claude Code and Codex** can use the installed binary outside this repository. [Set up the plugin or the Codex skills](../integrations/README.md#the-plugin-and-the-codex-skills).
- **Try the examples without compiling.** Run `~/.local/bin/rehearsal --version` and download **Source code** from the [matching release tag](https://github.com/windoliver/rehearsal/releases). Unpack it and run `REHEARSAL_BIN="$HOME/.local/bin/rehearsal" ./start demo` in that folder. The `map`, `case`, `field` and `updates` examples work the same way. Files on `main` can require a newer binary. The calibration example and guided replays need the [build tools](getting-started.md#build-tools).

## Update or remove

To update, run the install command again. Then restart the server with `rehearsal down` and `rehearsal up`.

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
