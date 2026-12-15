# The Last Ark design system

A screen should answer one question. What do we know, what could happen, or what actually happened? Keep the original record, the model’s assumption and the measured outcome distinguishable even with all motion turned off.

[![Ark night. The four color roles, five-step explanation, and private message example.](../docs/media/last-ark/components.png)](../docs/media/last-ark/daylight.png)

[Daylight example](../docs/media/last-ark/daylight.png) · [Film and interactive story](../docs/media/last-ark/README.md) · [Live app recordings](../docs/media/demos/README.md)

## Try the components

From the repository root, run `npm --prefix web ci` once, then `npm --prefix web run design`. The development page uses the app’s actual styles, evidence badges, panels, message scene and five-step example. Switch to **Daylight**, advance to **Feedback**, and try a narrow window. The page has no account, data folder or server connection to Rehearsal.

## Visual language

| Meaning | Token | Pair it with |
|---|---|---|
| Primary action or current step | `--gold`, `--starlight` | A verb or step number. Use one primary action per task. |
| Observed evidence | `--observed` | A solid connection, source and date. Co-occurrence says nothing about influence. |
| Model assumption | `--assumption` | A dashed connection and an explanation of what to check. |
| Simulated outcome | `--mint`, `--emerald` | A clipped green frame, outcome, basis and interval. |
| Recorded outcome | `--ink`, `--surface` | An unframed observation, correction status and score where available. |

Use [tokens.css](src/styles/tokens.css) for both themes. Use Archivo for questions, Plex Sans for explanations and Plex Mono for compact labels, times and counts. Start with `--heading-font` and `--label-font`. Use `--sp-*`, `--r` and `--r-panel` for spacing and corners. Keep all text at 4.5∶1 contrast or higher.

The harbor sits behind the title, with a gradient fading to paper before content. Keep controls on opaque surfaces. At narrow widths the clock replaces the panorama. The Timekeeper’s dial follows active jobs and pauses with them. Preserve a complete still frame for reduced motion. The portrait belongs to the film. A person in a record gets a labeled sprite, never a likeness.

## Use the existing parts

| Need | Starting point | Check |
|---|---|---|
| An overview | [Head](src/app/common.tsx), [Panel](src/parts/Panel.tsx) and [GroundingBadge](src/parts/Badge.tsx) | Give the answer first. Put supporting detail behind an expandable control. |
| A relationship | [KnowledgeMap](src/screens/KnowledgeMap.tsx) | Keep the selected subject in place. Give keyboard and touch users the same explanation as pointer users. Count omitted links. |
| A result | [IntervalBar](src/parts/IntervalBar.tsx), [RunMatrix](src/screens/decision/StoryScene.tsx) | Show sample size and basis. Each filled square counts a completed raw run. An adjusted estimate has its own label. |
| A story | [StoryButton](src/stage/Stage.tsx) and the [renderer](src/stage/paint.ts) | Opt in, pause, skip, close and return focus. Keep the underlying text and score accessible. |

## Happen twice

![The green frame holds the 62% forecast. The recorded reply took 15 minutes.](../docs/media/last-ark/outcome.png)

The stage paints a fixed 480 × 270 grid from a saved result and an elapsed time. The default People story lasts 18 seconds. A scored Ledger entry lasts 12. Kingdom and Office share the same data. The reduced-motion version shows all scenes as stills.

| Scene | Source of truth |
|---|---|
| Record | The saved decision or forecast question. |
| Options | Choice descriptions from the comparison. |
| Rehearsal | The currently explored option or the original forecast. |
| Comparison | Shares, 80% intervals and counts from completed runs. |
| Assumption | The comparison’s declared basis. Shared reply models get an explicit caveat. |
| Choice | A recorded action takes precedence. Otherwise show the recommendation or explain why it is withheld. |
| Real life | The saved forecast beside the current, unsuperseded observation. |
| Score | The score already on that Ledger row. |

The stage never sends a message, runs an extra simulation, or infers a person's attitude from a reply. A received reply can still be a refusal. Open, void and superseded rows have no outcome story.

## Extend a pack

See [the People declaration](../packs/people/storyboard.json). For a bundled pack, put a `storyboard.json` beside its `pack.yaml`. The build discovers the file using the pack prefix of the lead question. Rebuild the web app and the server. Installing a data folder at runtime does not load new rendering code.

- `defaultSkin` selects `kingdom` or `office`.
- `scenes` lists the six comparison scenes in order. The opening record is optional. Keep the assumption and choice.
- `props` maps each exact choice ID to `bird` for a personal note, `letter` for a formal message, `lantern` for a request through another person, `clock` for waiting or `table` for a meeting. Only use a prop the action supports. A table represents the agenda, without inventing attendees.
- A missing prop, invalid plan, withheld inputs, incomplete run, failed sample or unsupported choice count leaves the text view available. The comparison stage supports two to four choices. The current release includes a declaration for People.

[Story plans](src/stage/story.ts) contain a version, a result fingerprint, a skin and scene references. Labels, counts, predictions and outcomes come from the current result. An edit cannot inject captions or invent a fact. A changed result invalidates its previous plan. [Agent and export examples](../integrations/README.md#watch-and-export-a-story) use the same renderer.

## Review a change

Run `npm --prefix web run check`. Rebuild the local server and run the [live checks](README.md). Check keyboard focus, the 320 px view, daylight, night and reduced motion. Exercise an empty or partial state, a tie, a withheld recommendation, and an outcome corrected by later evidence. Refresh any affected [walkthrough](../docs/media/demos/README.md) together with its transcript.

The [design preview](src/design-system.tsx) is development-only. The visual assets are bundled locally. GIF export uses [gifenc](public/gifenc-license.txt) on demand.
