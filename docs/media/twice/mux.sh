#!/usr/bin/env bash
set -euo pipefail
name=film
ffmpeg -nostdin -v error -y -i storm-silent.mp4 -f s16le -ar 48000 -ac 2 -i effects.raw -c:v copy -af volume=3.5dB -c:a aac -b:a 192k -movflags +faststart -metadata comment='J. S. Bach, Prelude in C major BWV 846, adapted from the 1866 Kroll edition' -metadata title='Rehearsal | Twice (Gate cut)' "$name.mp4"
ffmpeg -nostdin -v error -y -i "$name.mp4" -vn -c copy effects.m4a
