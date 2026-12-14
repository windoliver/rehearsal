# The Birthday Kite

[Watch the delivery comparison in Rehearsal](../demos/order.md) · [Film with sound · 42 seconds](film.mp4?raw=1) · [Back to Rehearsal](../../../README.md)

![A parent rewinds a late delivery and compares two order dates.](birthday-kite.webp)

A parent promises a birthday kite. It arrives too late. Then the scene rewinds. That was a simulation, and there are still two weeks to decide.

## What the parcels mean

The parent compares ordering today with waiting a week. Each little parcel is one run where the gift had still not arrived by the birthday. Both choices use the same deadline, 14 days from today.

| Choice | Runs | On time | Late |
| --- | ---: | ---: | ---: |
| Order today | 120 | 103 | 17 |
| Wait a week | 120 | 73 | 47 |

The [invented order](evidence/quoted.csv) has a five-day quote. Rehearsal [assumes a range of arrival times](../../../packs/delivery/behaviours/lead_time.yaml). It held back a recommendation because it had no past results to check against. The model only compares arrival. The parent chooses to order that day and makes a spare kite.

## Where the numbers came from

This cut uses a saved PO-201 comparison from a development build. Its four choices included asking the supplier and holding the order. Neither places an order, so the film follows the other two. The app stopped at 120 primary runs per choice for this job. Counts can change on another run.

The exact build commit for the film was not recorded. The [four-choice walkthrough](../demos/order.md) shows a separate run in the app. The current comparison checks the two leading choices every 40 runs. See [how to read the results](../../model-coverage.md).

[Film data](data.json) · [Simulation output](evidence/app-output.json) · [Decision](evidence/card.json) · [Compare screen](evidence/compare.json) · [Individual answers](evidence/base-answers.json)

## Verify or rebuild

Use Node.js 22 or newer, npm, FFmpeg with libx264 and ffprobe. From this directory, run

```sh
npm ci
node verify.cjs
npm test
```

The verifier compares the film data with the saved job, the decision, the Compare screen and the individual primary runs. It checks the decoded results frame against a fresh render, then checks the duration and original audio. It needs no credentials or environment variables.

Run `npm run render` to write `build/film.mp4` with the audio copied from the checked-in movie. Run `bash preview.sh` for the short preview GIF. The README plays the full 42 seconds as a silent animated WebP. The original MP4 includes sound.

## Sound credit

The score adapts the opening of J. S. Bach’s Prelude in C major, BWV 846, after the [1866 Franz Kroll edition](https://imslp.org/wiki/Prelude_and_Fugue_in_C_major%2C_BWV_846_%28Bach%2C_Johann_Sebastian%29). It reprises the opening before a held closing chord. The film uses [Salamander Grand Piano V3 by Alexander Holm](https://github.com/sfzinstruments/SalamanderGrandPiano), licensed under [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/). Individual piano notes were resampled, sequenced, and mixed with synthesized effects. Keep this credit and the film’s attribution metadata when sharing the audio version.
