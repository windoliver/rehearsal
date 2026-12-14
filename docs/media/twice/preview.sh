#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
ffmpeg -nostdin -v error -y -i film.mp4 -an -filter_complex "[0:v]select='gte(t,31.34)*lt(t,33.34)+gte(t,46.5)*lt(t,53)+gte(t,55)*lt(t,56.5)+gte(t,61.5)*lt(t,64)',setpts=N/(24*TB),fps=9,scale=512:288:flags=lanczos,split[raw][forpal];[forpal]palettegen=max_colors=160:stats_mode=diff[pal];[raw][pal]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle" -loop 0 preview.gif
