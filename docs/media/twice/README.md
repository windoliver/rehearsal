# Twice

[Watch the film with sound · 64s](film.mp4?raw=1) · [Download the interactive demo](play.html?raw=1) · [See the app in action](../demos/README.md)

![A station worker tries a later closing time and then holds the gate for two children.](preview.gif)

The station log says the gates shut at 5:40. Maya’s message from the last bus arrived eight minutes later. Nyra turns back the clock so the station worker can try the same arrivals against 30 closing times. At 0:46 the worker holds the gate in the simulation. At 0:50 the worker makes that choice in the story.

The people, messages and flood are fictional. This film and demo use a [standalone timing model](rules.js). The replay illustrates how to check a decision against a known outcome. It provides no evidence about real evacuations or the accuracy of the Rehearsal app.

## Try it

Save [play.html](play.html?raw=1) and open it in your browser. It runs offline. Leave the gates at 5:40 PM and switch between **Timetable** and **Last flood**. With the timetable, everyone makes the trains. The recorded arrivals in the story leave 12,000 people outside, matching last year’s count.

Select **Try 5:48 PM**. Then delay the buses by one minute. All 30 closing times now miss one of the two requirements.

## Why the window is one minute wide

The trains have 60,000 seats. By 5:30, 48,000 people are at the station. Eight groups arrive on buses. The timetable puts them at the gates from 5:33 through 5:40. Last year’s records put them there from 5:41 through 5:48.

People arriving in the closing minute can board. The model allows 11 minutes from gate closure to clearing the bridge. Trains must finish strictly before the 6:00 flood.

| Gates close | People left outside | Crossing ends |
| --- | ---: | --- |
| 5:47 | 1,500 | 5:58 |
| 5:48 | 0 | 5:59 |
| 5:49 | 0 | 6:00, when the flood arrives |

The model tries each minute from 5:30 through 5:59. With last year’s arrivals, 18 choices close too early and 11 finish too late. Only 5:48 works. These are distinct choices in an invented scenario. The counts do not measure the odds of success.

## Verify and rebuild

Use Node.js 22 or newer, npm, FFmpeg with libx264 and AAC, and FFprobe. Run these commands in this directory.

```sh
npm ci
npm test
node verify.cjs
```

The tests cover the replay, both neighboring minutes, changed inputs and the two gate shots. The verifier checks 11 decoded frames against fresh renders. It also checks the movie’s duration and size, the animated preview and the code and audio embedded in the offline demo.

Run `npm run build` to regenerate the MP4, GIF and offline HTML in this directory. Run `bash preview.sh` to regenerate only the GIF. To inspect single frames, run `node render.cjs 12.7 32 43 48 52`.

For optional browser checks, install Playwright and its Chromium browser. Run `node test-ui.cjs` for the offline controls and mobile layout. Run `node playback.cjs` with H.264 support to check the timeline and both gate shots at normal speed.

The two versions of the gate use the same animation in [gate.js](gate.js). The scene timings are in [film.js](film.js). [magic.js](magic.js) draws Nyra and her clock.

## Music

The score is a newly rendered adaptation of J. S. Bach’s Prelude in C major, BWV 846, from The Well-Tempered Clavier, Book I. The source is the public-domain [Franz Kroll edition, Bach-Gesellschaft Ausgabe XIV, Leipzig, 1866, pp. 3–4](https://s9.imslp.org/files/imglnks/usimg/9/96/IMSLP02206-BWV0846.pdf), catalogued as [IMSLP 02206](https://imslp.org/wiki/Prelude_and_Fugue_in_C_major,_BWV_846_(Bach,_Johann_Sebastian)#IMSLP02206). The adaptation uses a reduction with layered plucked and bell sounds, sustained string timbres, octave changes, retimed pacing and a final held chord. No existing recording was used.

## Character craft

The original crew artwork uses a 64 × 64 cell, (32,58) foot pivot and four-tone palettes. Pose tracks were measured from the CC0 studio_64 top-down east walk and idle mannequins and uni_wave_beckon action in [nb3-pixel-character-craft at 8cacabad](https://github.com/cayden970207/nb3-pixel-character-craft/tree/8cacabad295844f3895642c331fbdcb8c5fbe552). The side view is mirrored for leftward movement. Walks use 9 fps, the wave uses 5 fps and idle uses 6 fps. Closeups and story action are custom drawn.

The measured tracks are embedded for offline use. cast.png previews the four strips. cast-qc.json contains the strip measurements from the project's measure_strip_qc function. To reproduce them, clone the linked project into craft at that revision, run `node measure.cjs` to refresh the pose data, `node inspect.cjs` to generate the test strips and `uv run --with numpy --with pillow python check-motion.py` to check them.
