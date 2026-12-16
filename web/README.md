# Rehearsal screens

Start UI changes with the [Last Ark design system](design-system.md). It includes the component preview, the meaning of the frames, and the checks for new stories.

[Run the demo](../README.md#quickstart) to use the real app with invented data. [Open the seven stories](../docs/tour.html) from the checkout to explore screenshots and commands without installing anything.

| Mode | What you see |
|---|---|
| **Live app** | The Rust binary serves all eight screens from the selected folder. Today, World, Ledger and Sources appear in navigation. Choose a situation for Compare, open one simulation for Runs, choose a person for Rehearse, or select a World node for its Entity card. |
| **Fixture preview** | Vite and standalone builds read invented JSON from `public/fixtures/`. All eight destinations have example links. Preview actions leave the app’s data folder untouched. |

Vite bundles scripts, styles and fonts into `dist/`. [The server build](../crates/server/build.rs) embeds the result, excluding fixtures. After changing a screen, build the web files first and then rebuild and restart the binary. All live page requests use the local server. Enabled connectors can read external services.

On a new folder, **Today** opens with **What happened today?** Describe a conversation, an event or a decision in your own words and choose **Sort it**. [Rules in the browser](src/capture/sort.ts) sort it into people, projects and organizations, links and decisions, with no model and nothing sent. A pop-up asks only for what the words do not say. Review the four columns, then choose **Confirm and save** or **Save as drafts**. Later, **Describe a situation** opens the same box, with editable examples for a subject you choose. **Add a person** still opens the full interview in **World**. A held-back recommendation still lets you compare and practise. In **Sources**, the export picker uses the sender addresses you enter. Dropping or pasting into the Inbox shows a receipt. **Ledger → Export CSV** covers Ledger rows. [Full export and erasure](https://github.com/windoliver/rehearsal/issues/34) are separate.

### Pixel characters

The live app opens in Ark night. Use `/theme` for daylight. The harbor and the Timekeeper come from [The Last Ark](../docs/media/last-ark/README.md). A twelve-frame dial surrounds the portrait. Reduced motion holds a still frame.

The [chat](../docs/media/demos/chat.md) and [field](../docs/media/demos/relay.md) scenes use three fictional characters. The artwork stays in [public/pixel](public/pixel/). Changing a model or importing a person's records never generates a portrait.

The characters were drawn on a 64 × 64 pixel grid using the [CC0 conversation pose guide](https://github.com/cayden970207/nb3-pixel-character-craft/blob/8cacabad295844f3895642c331fbdcb8c5fbe552/mannequins/actions/uni_chat_skeleton.png) from **nb3-pixel-character-craft**. Its [sheet assembler](https://github.com/cayden970207/nb3-pixel-character-craft/blob/8cacabad295844f3895642c331fbdcb8c5fbe552/tools/assemble_sheet.py) mirrored and checked the frames with `studio_64` and `action2`. The tool is only needed to make new sheets.

Each of the three actor sheets contains four right-facing poses across the top and their left-facing counterparts below. Keep the feet on row 58. [StoryScene](src/screens/decision/StoryScene.tsx) selects the active role. [The animation](src/styles/story-scene.css) plays each gesture twice and holds the first pose when reduced motion is enabled.

### First-use design and checks

| Design decision | Reason | Check |
|---|---|---|
| Let the first step be a story, sorted for review. Ask only for what is missing, and save nothing until you choose how. | People describe a day as one story, not as separate records ([issue 156](https://github.com/windoliver/rehearsal/issues/156)). | [A first day, drafts, corrections and left-out names](e2e/capture.live.spec.ts), [the rules](test/capture.test.ts) |
| Show a single primary action on an empty Today. Keep settings under a disclosure. | [Carbon’s empty states](https://carbondesignsystem.com/patterns/empty-states-pattern/) and [NN/g on progressive disclosure](https://www.nngroup.com/articles/progressive-disclosure/) guide the first step and placement of optional controls. | [First launch, keyboard, phone and reload](e2e/first.live.spec.ts) |
| Start from a conversation, check the evidence and explore one choice at a time. | A shared transcript shows participation. A typed link or claim needs review. The person’s card keeps the supporting excerpts and editable statements together. | [Mail import, transcript speakers, corrections and choice controls](e2e/discover.live.spec.ts) |
| Show the actual names of both ends of a relationship before confirming it. Keep a saved draft available after refresh. | People need to recognise and correct what they entered. See [GOV.UK on reviewing answers](https://design-system.service.gov.uk/patterns/check-answers/). | [Supplier, numeric estimate and link](e2e/world.live.spec.ts) |
| Pair the graph with linked names, and each tour image with text explaining the result. | [W3C guidance on complex images](https://www.w3.org/WAI/tutorials/images/complex/) calls for an accessible account of relationships and values. | [Offline stories at 320, 390 and 1,280 px](e2e/tour.spec.ts) |
| Explain an unrankable set of choices immediately. Keep practice on people’s cards. | A missing shared outcome cannot turn into a result by waiting. A project cannot reply to a draft. | [Project, person and decision paths](e2e/decision.live.spec.ts) |

## Try a delivery simulation

Ask your agent to run the following example in a fresh demo folder.

> Add Kestrel as a delivery/supplier and PO-201 as a delivery/order. Use the invented quotes in packs/delivery/fixtures/exports/quotes.csv with the delivery/quotes_csv importer. Compare ordering today, ordering in a week, asking the supplier about timing and holding the order. Show me the 14-day result and one run. Leave the decision open.

The CSV gives PO-201 a five-day quote. The [delivery model](../packs/delivery/ODD.md) supplies an assumed range of delivery times. Asking about timing and holding both leave the order unplaced, so neither produces a delivery. There is no estimate of the supplier's answer. No order is sent.

New folders include delivery 0.1.1. Existing folders keep their installed versions. If **World → Model settings → Packs** shows delivery 0.1.0, ask the agent to update that pack from `packs/delivery` before trying this comparison. [The browser test](e2e/world.live.spec.ts) checks the four choices against the running application.

## Fixture preview

Run these commands from `web/` with [Node.js and npm](../README.md#quickstart).

```sh
npm ci
npm run dev
```

Open [Today](http://127.0.0.1:5173/today) or use the port Vite prints. Use the paths in the [screenshots table](#screenshots) to jump to a screen. Stop Vite with Ctrl+C.

To follow the [video](../docs/media/README.md), find the Atlas delay on **Today**, choose **Compare choices**, then open **Rehearse** and **Ledger** in the sidebar. These screens show a fixed story. The standard app supports draft practice and past records. Maya’s sample replies are part of the preview.

The default state is `filled`. Append `?fixture=empty`, `?fixture=loading` or `?fixture=failed` to try other states. Compare also has `/s/atlas-slip?fixture=running` and `/s/atlas-slip?fixture=paused`. The app server always uses live data, even with a fixture query.

## Live browser example

To check that forecasts open and settle in a temporary data folder, run this from `web/` after `npm ci`. Playwright starts and stops the [example server](../crates/server/examples/live_screens.rs) on a free local port and removes the folder.

```sh
npx playwright install chromium
npm run build
cargo build --locked -p server --example live_screens
npm run e2e:live -- -g 'forecasts open'
```

The [test](e2e/live.spec.ts) imports `first.mbox` with an invented pack and two people. A fixed predictor supplies 62% for Maya and 27% for Dan. The test advances the clock and adds `later.mbox` through Sources. Ledger shows a reply after two hours for Maya and no reply for Dan. The [production scoring engine](../crates/server/src/wire.rs) plays the pack behaviours 40 times per eligible forecast. The [decision simulator](../crates/advisor/src/runs/) runs a separate comparison for each choice. The bundled people pack does not declare the mail replay’s `scoring/reply` observer.

## Calibration over time

Run `./start calibration` from the repository root. The [replay](../crates/server/tests/fixtures/calibration.rs) opens 30 requests per person each month, with one thread per request. A fixed predictor supplies 90% and 10% before adjustment. The [shadow forecaster](../crates/scoring/src/shadow.rs) commits each probability before any reply from that batch is stored. A later mailbox check lets the observer settle silence. The example process exits after preparing the data. The normal app serves Ledger.

- **Monthly comparison.** Scored forecasts with two possible outcomes are grouped by their original UTC commit month and setup. The comparison appears when a setup spans two scored months. It shows up to 12 populated months for each of the three most recent setups with scores. The all-time chart remains available. The top tiles use a rolling 30 days by score date. They name the Brier score “How close the forecasts were” and the calibration error “How honest the percentages were”, and say when the score is worse than the simple estimate, the best baseline.
- **Calibration error.** Group the committed probabilities into ten equal ranges. In each range, measure the absolute difference between the mean forecast and the observed frequency. Average the differences by group size. The comparison shows percentage points (pp) and rounds only for display. September’s two groups each missed by 30 points in opposite directions.
- **Brier score.** For each binary forecast, square the difference between its probability and the result (1 or 0), then average. Lower is better. Scoring uses the current answer once per forecast, including after a correction. Open, void, backtest and numeric rows stay out of the monthly calculation.
- **Adjustment.** The [weekly calibration map](../crates/scoring/src/calibrate.rs) needs at least 50 prior scores under the same setup and varying inputs. It adjusts future automatic forecasts. The [separate learning backtest](../crates/learn/src/calibration.rs) evaluates candidate changes. The monthly chart measures actual committed forecasts and cannot establish why performance changed.

To reproduce the [browser check](e2e/first.live.spec.ts) after building the app and the example server, run `npm --prefix web run e2e:live -- -g 'calibration demo'` from the root. Set `CALIBRATION_SHOTS=1` to update the captures.

## Screenshots

### Screen width

The screens support viewports from **390 CSS pixels** wide, including a 780 px window at 200% browser zoom. Below 720 px the navigation moves above the content. Wider windows keep the sidebar.

When columns are out of view, a note above the table tells you which way to scroll. Swipe across the table, use the arrow buttons, or Tab to the table and press the left or right arrow key. The first column stays in view so you can match a score or state to its row.

| Fixture preview | Light | Dark |
|---|---|---|
| Both ends of each table at 720 px | [Light](shots/width/tables-light.png) | [Dark](shots/width/tables-dark.png) |
| All screens at 390 px | [Light](shots/width/phone-light.png) | [Dark](shots/width/phone-dark.png) |

### Live screens and scenarios

The first pairs show production screens captured with invented inputs. Mail settlements and cash balances use a controlled clock. Older archive examples may show the earlier navigation or scoring format. The [tour](../docs/tour.html) labels each example.

| Screen | Light | Dark |
|---|---|---|
| First launch on Today | [Light](shots/live/first-today-light.png) | [Dark](shots/live/first-today-dark.png) |
| Source evidence and suggested decision | [Light](shots/live/source-profile-light.png) | [Dark](shots/live/source-profile-dark.png) |
| Person interview | [Light](shots/live/first-person-light.png) | [Dark](shots/live/first-person-dark.png) |
| Empty Sources | [Light](shots/live/first-sources-light.png) | [Dark](shots/live/first-sources-dark.png) |
| Mail and a sensitive work source | [Light](shots/live/connectors-light.png) | [Dark](shots/live/connectors-dark.png) |
| Every group on the map, from 500 invented entities | [Light](shots/live/map-groups-light.png) | [Dark](shots/live/map-groups-dark.png) |
| The entities of one group | [Light](shots/live/map-group-light.png) | [Dark](shots/live/map-group-dark.png) |
| One entity, opened from its group | [Light](shots/live/map-entity-light.png) | [Dark](shots/live/map-entity-dark.png) |
| Knowledge map and simulation results | [Light](shots/live/knowledge-map-light.png) | [Dark](shots/live/knowledge-map-dark.png) |
| Details beside the map | [Light](shots/live/map-details-light.png) | [Dark](shots/live/map-details-dark.png) |
| All details beside the map | [Light](shots/live/map-all-details-light.png) | [Dark](shots/live/map-all-details-dark.png) |
| An entity expanded to everything attached to it | [Light](shots/live/map-expanded-light.png) | [Dark](shots/live/map-expanded-dark.png) |
| A guide on the map, with what its points are tied to | [Light](shots/live/guides-map-light.png) | [Dark](shots/live/guides-map-dark.png) |
| The same guide on a phone | [Light](shots/live/guides-map-phone-light.png) | [Dark](shots/live/guides-map-phone-dark.png) |
| A guide by chapter, and the decision that used a point | [Light](shots/live/guides-methods-light.png) | [Dark](shots/live/guides-methods-dark.png) |
| The same list on a phone | [Light](shots/live/guides-methods-phone-light.png) | [Dark](shots/live/guides-methods-phone-dark.png) |
| World and a relationship | [Light](shots/live/tour-graph-light.png) | [Dark](shots/live/tour-graph-dark.png) |
| A new supplier kind | [Light](shots/live/tour-kind-light.png) | [Dark](shots/live/tour-kind-dark.png) |
| Relationship on a phone | [Light](shots/live/vendor-graph-light.png) | [Dark](shots/live/vendor-graph-dark.png) |
| Packing time range | [Light](shots/live/tour-number-light.png) | [Dark](shots/live/tour-number-dark.png) |
| Revised belief and evidence | [Light](shots/live/tour-card-light.png) | [Dark](shots/live/tour-card-dark.png) |
| [One-time agent handoff](../integrations/README.md#use-an-existing-connector) | [Light](shots/live/tour-handoff-light.png) | [Dark](shots/live/tour-handoff-dark.png) |
| Past evidence for Maya | [Light](shots/live/tour-evidence-light.png) | [Dark](shots/live/tour-evidence-dark.png) |
| Maya’s question | [Light](shots/live/tour-decision-light.png) | [Dark](shots/live/tour-decision-dark.png) |
| Tomas’s unanswered request | [Light](shots/live/tour-proactive-light.png) | [Dark](shots/live/tour-proactive-dark.png) |
| Comparison and intervals | [Light](shots/live/tour-compare-light.png) | [Dark](shots/live/tour-compare-dark.png) |
| An unranked project | [Light](shots/live/project-compare-light.png) | [Dark](shots/live/project-compare-dark.png) |
| Run timeline | [Light](shots/live/tour-runs-light.png) | [Dark](shots/live/tour-runs-dark.png) |
| Draft practice | [Light](shots/live/tour-practice-light.png) | [Dark](shots/live/tour-practice-dark.png) |
| Recorded choice | [Light](shots/live/tour-ledger-light.png) | [Dark](shots/live/tour-ledger-dark.png) |
| Method drafts and a claim | [Light](shots/live/tour-policy-light.png) | [Dark](shots/live/tour-policy-dark.png) |
| Balance paths | [Light](shots/live/money-compare-light.png) | [Dark](shots/live/money-compare-dark.png) |
| Recorded statement | [Light](shots/live/money-ledger-light.png) | [Dark](shots/live/money-ledger-dark.png) |
| Sources after import | [Light](shots/live/sources-after-light.png) | [Dark](shots/live/sources-after-dark.png) |
| Sources with stale data | [Light](shots/live/sources-stale-light.png) | [Dark](shots/live/sources-stale-dark.png) |
| Ledger with open forecasts | [Light](shots/live/ledger-open-light.png) | [Dark](shots/live/ledger-open-dark.png) |
| Ledger after settlement | [Light](shots/live/ledger-settled-light.png) | [Dark](shots/live/ledger-settled-dark.png) |
| Ledger with an earlier reply | [Light](shots/live/ledger-earlier-reply-light.png) | [Dark](shots/live/ledger-earlier-reply-dark.png) |
| Ledger with stale data | [Light](shots/live/ledger-stale-light.png) | [Dark](shots/live/ledger-stale-dark.png) |
| [September · first 60 forecasts](../docs/tour.html#calibration) | [Light](shots/live/calibration-sep-light.png) | [Dark](shots/live/calibration-sep-dark.png) |
| [October · after adjustment](../docs/tour.html#calibration/2) | [Light](shots/live/calibration-oct-light.png) | [Dark](shots/live/calibration-oct-dark.png) |
| [November · changed behaviour](shots/live/calibration-nov-phone.png) | [Light](shots/live/calibration-nov-light.png) | [Dark](shots/live/calibration-nov-dark.png) |
| [Ledger history](e2e/ledger-history.md) | [Light](shots/live/ledger-history-light.png) | [Dark](shots/live/ledger-history-dark.png) |

### Fixture screens beside the design

Each pair compares the built preview with the [§09 mock-up](../docs/design.html). Compare has two examples.

| Screen | Preview path | Light | Dark |
|---|---|---|---|
| Today | `/today` | [Light](shots/today-light.png) | [Dark](shots/today-dark.png) |
| Compare · people | `/s/atlas-slip` | [Light](shots/compare-light.png) | [Dark](shots/compare-dark.png) |
| Compare · money | `/s/lease-renewal` | [Light](shots/compare-money-light.png) | [Dark](shots/compare-money-dark.png) |
| Runs | `/s/atlas-slip/runs/0417` | [Light](shots/runs-light.png) | [Dark](shots/runs-dark.png) |
| Rehearse | `/chat/maya` | [Light](shots/rehearse-light.png) | [Dark](shots/rehearse-dark.png) |
| World | `/world` | [Light](shots/world-light.png) | [Dark](shots/world-dark.png) |
| Entity card | `/world/person/maya` | [Light](shots/entity-light.png) | [Dark](shots/entity-dark.png) |
| Ledger | `/ledger` | [Light](shots/ledger-light.png) | [Dark](shots/ledger-dark.png) |
| Sources | `/sources` | [Light](shots/sources-light.png) | [Dark](shots/sources-dark.png) |

## Development

Run scripts with `npm run <script>` from `web/`. For the whole repository, run [`./preflight`](../docs/getting-started.md#verify-locally) from the root.

| Script | What it does |
|---|---|
| `build` | Type-checks with `tsc --noEmit` and builds `dist/` with Vite. |
| `schema` | Generates `schema/*.schema.json` from the view models in `src/view/`. |
| `test` | Checks schema freshness, fixtures, colours, contrast and shared components with Vitest. |
| `e2e` | Runs Chromium against `dist/` with off-machine requests blocked. Covers panel states, settings links, keyboard, touch, contrast and layouts from 390 to 1,440 px. |
| `check` | Runs `build`, `test` and `e2e`. Install Playwright's Chromium first. |
| `e2e:live` | Tests first launch with the production CLI and the forecast loop with `live_screens`. Build both the example and the CLI (`cargo build --locked -p cli`) after `npm run build`. |
| `shots` | Regenerates the fixture comparisons from `dist/` in both themes under `shots/`. |

[The data loader](src/data/source.ts) selects live views when the server marks the page with `rehearsal-data` set to `live`. Otherwise it reads `<state>.json` or `<key>.<state>.json` from the screen's fixture directory. [Screens](src/screens/) share [components](src/parts/) and [design tokens](src/styles/tokens.css). Charts and the World graph use SVG.
