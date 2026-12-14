#!/bin/sh
# Installs the released `rehearsal` binary for this machine. The guide is docs/install.md.
#
#   curl -fsSL https://raw.githubusercontent.com/windoliver/rehearsal/main/install.sh | sh
#
# The Claude Code plugin's launcher does the fetching, so there is one check: the
# archive must match the hash pinned in integrations/claude/release.pins. A download
# that does not match is never run, and an installed binary is left as it was.
#
# $REHEARSAL_INSTALL_DIR replaces ~/.local/bin. $REHEARSAL_INSTALL_FROM replaces the
# address of the launcher and its pins, for a mirror or a test.
set -eu

# One function, called on the last line: a download cut short runs nothing.
main() {
  from=${REHEARSAL_INSTALL_FROM:-https://raw.githubusercontent.com/windoliver/rehearsal/main/integrations/claude}
  dir=${REHEARSAL_INSTALL_DIR:-$HOME/.local/bin}

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  mkdir "$tmp/bin"
  for file in release.pins bin/rehearsal; do
    if command -v curl >/dev/null 2>&1; then
      curl -fsSL -o "$tmp/$file" "$from/$file"
    else
      wget -q -O "$tmp/$file" "$from/$file"
    fi
  done

  # The launcher fetches the archive, checks it, then runs the binary once.
  version=$(CLAUDE_PLUGIN_DATA="$tmp/data" sh "$tmp/bin/rehearsal" --version)

  mkdir -p "$dir"
  # A rename, so a running server keeps its old file and nobody sees half a binary.
  mv "$tmp"/data/*/*/rehearsal "$dir/.rehearsal.new"
  mv -f "$dir/.rehearsal.new" "$dir/rehearsal"

  echo "Installed $version in $dir/rehearsal"
  case ":$PATH:" in
    *":$dir:"*) echo 'Start it with: rehearsal up' ;;
    *)
      echo "$dir is not on your PATH. Add this line to your shell profile, then open a new terminal:"
      echo "  export PATH=\"$dir:\$PATH\""
      echo "Start it with: $dir/rehearsal up"
      ;;
  esac
}
main
