#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
npm test
node sound.cjs
node render.cjs render
bash mux.sh
node pack.cjs
ffmpeg -v error -xerror -i film.mp4 -f null -
bash preview.sh

node verify.cjs
