# Six hours at Cedar Ridge

A remote survey station has six hours of relay access left. Upload now, or wait for the next batch of samples? A signal check takes an hour. Skipping this window leaves the data at the station.

Give Claude Code or Codex this request in the repository.

> Start the Cedar Ridge demo. Show me the relay map, the guide and what the model actually uses. Compare all four choices and try the seven-hour log. Ask before accepting guidance or changing the estimate.

## Follow the decision

[Watch one upload cross the mountains · 28s](media/demos/relay.md). In **Why the runs split**, each square is a completed run. Blue means the survey arrived on time. Open **Runs** and choose **Replay run** to follow a single upload. The highlighted step and the picture move together.

`./start field` opens an isolated demo with the [invented world](../integrations/examples/fieldsite-world.json), [field guide](../integrations/examples/fieldsite-guide.txt) and [station pack](../integrations/examples/fieldsite/pack.yaml). The [offline tour](tour.html#thinking) shows the same story.

1. **Inspect the link.** In **World**, select **North Relay** on Cedar Ridge’s map. The team suspects a shared link adds delay. The arrow is their assumption. Ask for queue times before modeling that effect.
2. **Check the guide.** In **Methods**, select the signal-check move. Read **Source passage**. To try it, choose **Edit mapping → Pack template → fieldsite/check_signal → Accept**. Leave the claim about faster transfers open.
3. **Compare.** In **Today → Compare choices**, choose **Ask for a signal check** and open **Guidance used**. The method appears only for the matching choice. Leave it unchecked unless it informed your decision. Open a run to see when the survey starts and whether a receipt arrives in time.
4. **Review an observation.** In **Sources**, paste the [relay log](../integrations/examples/fieldsite-observation.txt) as a **record**. Open **Today → What changed → Cedar Ridge → Review estimate**. The working estimate is still four hours. Was this seven-hour transfer typical? Save seven to try the correction.
5. **Replay.** Ask the agent to compare again using the same seed. Open the first result to check that it still uses four hours.

**What this model measures.** The station’s estimated duration sets the center of the upload-time distribution. The signal check only delays the upload. If a check improves the signal, that benefit needs evidence and a separate rule. The current goal gives no credit for extra samples or for saving energy. A tie or a withheld recommendation is a valid result.

## Bring your own context

[Add a second station to the same relay](import-and-extend.md#add-a-second-station) or start with your own material.

> Use this project brief and playbook. Show me the people, constraints and links you found. Preview the model before saving it. Explain what we can simulate and what is missing.

Give the agent only the approved files or [connector scope](../integrations/README.md#use-an-existing-connector). It can prepare the JSON for you. A record is evidence. A world file proposes cards and connections. A guide proposes assumptions, moves, cues or questions. A pack supplies the rules a simulation can run.

| File | How to use it |
|---|---|
| [World](../integrations/examples/fieldsite-world.json) | Preview the entity IDs, effective ranges and arrows. Correct any unsupported assumption. Applying the file confirms the whole set. |
| [Guide](../integrations/examples/fieldsite-guide.txt) | Review the exact passage in **Methods**. Link a move, cue or measure to a compatible template or keep it as a note. Accepting a move leaves simulated shares unchanged. |
| [Pack](../integrations/examples/fieldsite/) | Reuse a compatible pack first. A new executable model needs inputs, behavior, choices and a measurable outcome. See [supported modeling methods](model-coverage.md#four-classes-in-the-design). |

<details>
<summary>World file and agent commands</summary>

The [example JSON](../integrations/examples/fieldsite-world.json) supports up to 256 entries in total and a 1 MiB file. Each entry has a one-line `sentence`. Omit unused arrays. For a pack kind such as `fieldsite/station`, install the reviewed pack in the chosen folder first.

| Array | Entry fields in addition to `sentence` |
|---|---|
| `kinds` | `name`, `event`, `dependencies`, `prediction`, `source`. Relay becomes `yours/relay`. |
| `entities` with `mode: "thing"` | `name`, `kind`, `event`, `dependencies`, `prediction`, `source` |
| `entities` with `mode: "person"` | `name`, `exchange`, `when`, `response`, `handle`, `source` |
| `entities` with `mode: "number"` | `name`, `kind`, `measure` with units, numeric `low`, `best`, `high`, `confidence` in percent |
| `links` | `from` and `to` entity IDs, `label`, `direction` (`up` or `down`), `strength` (`weak`, `medium` or `strong`) |

A `thing` or `number` can include an `identifiers` array. Each entry needs a field declared by its kind, the exact value and a source. For example, a `work/project` can include this array.

```json
{
  "identifiers": [
    {"key": "channel_id", "value": "C-harbor", "source": "Project brief"},
    {"key": "series", "value": "Harbor billing migration sync", "source": "Calendar"}
  ]
}
```

Projects also accept `thread_id`, `tracker_id`, `file_address` (attachment name, document title or file hash) and `link_address` (full URL). Repeat a field for several values. For a calendar without a series ID, use the exact meeting title. Proposals keep the source and account where each value appeared. Two cards claiming the same identifier in the same account get no matches from it.

A channel or thread entered by hand uses the account where it was observed. If it has yet to appear, it matches only records without an account. If several accounts share an ID, choose an account-specific proposal or specify the account in the world file’s top-level `identifiers` list. For example, use `{"entity":"harbor","source":"chat","account_id":"team","field":"channel_id","value":"C-harbor"}` for an existing card with ID `harbor`.

For an existing card, choose **World → Add something → A record identifier** or review repeated values in **Found in your records**. Confirmation dates the statement and matches earlier records too. **Remove** on the card releases that identifier and keeps the records.

In the terminal, choose `identifier` in `intake`. If a draft could belong to several cards, choose one with `intake confirm <draft-id> --entity <id>`. Folders with an earlier work pack keep that version until you upgrade it with `rehearsal --data "$folder" pack add packs/work` from the repository root.

Set `folder` to the user's data folder and `world` to the proposed JSON path. Preview without links first if you need the new IDs. Reuse confirmed IDs for existing cards. A conflicting name or handle needs review.

```sh
./target/debug/rehearsal --data "$folder" intake import "$world" --json
```

Only after approval of the full preview, apply the same file. Verify one returned ID with `context`. Keep any approved guide separate and review its drafts in the browser.

```sh
./target/debug/rehearsal --data "$folder" intake import "$world" --apply --json
./target/debug/rehearsal --data "$folder" context "$entity"
./target/debug/rehearsal --data "$folder" methods draft "$guide"
```

The demo applies its invented file once in a fresh folder. Reapplying it would duplicate the cards and is rejected. The [live tests](../web/e2e/extensibility.live.spec.ts) exercise preview, import, method mapping and all four simulated choices.

</details>

## Reproduce the three field videos

Run `./start field` from this checkout. The [comparison](media/demos/field.md) and [replay](media/demos/relay.md) show the same four-hour assumption. **Start now** wins the simulated comparison with 57 of 80 uploads on time (71.3%). The app holds back its recommendation because it has no scored track record yet.

For [feedback](media/demos/feedback.md), paste the [new log](../integrations/examples/fieldsite-observation.txt) into Sources as a record. Review the proposed seven hours in World. Save it and compare the four choices again. The simulation now records 42 of 120 on time (35%) for starting immediately. The earlier comparison keeps its original input.

The isolated launcher uses seed `3363905197`. The comparison checks the paired score gap every 40 runs. The first result counts 960 runs in total, from four choices, 80 runs each and three sets of assumptions. Only the original assumptions contribute to the paired ranking. Clock times in a path depend on when you start.

## Reproduce the 40-run lesson

The [end-to-end test](../crates/cli/tests/fieldsite.rs) installs the pack, imports the station, runs all four choices, hands in the relay log through the local document route, confirms the revised estimate and reruns. It then checks the original result again.

| Choice | Start | Arrived within six hours at the original estimate | After the correction |
|---|---|---:|---:|
| Upload now | Immediately | 24 of 40 | 14 of 40 |
| Ask for a signal check | In one hour | 24 of 40 | 7 of 40 |
| Wait for more samples | In three hours | 14 of 40 | 0 of 40 |
| Skip this window | No upload | 0 of 40 | 0 of 40 |

The table uses 40 runs per choice and seed 17. Each run set also tests two alternative values for the weakest input, for 480 runs total. This smaller example powers **How Rehearsal thinks**. The live field comparison above uses a different seed and adapts the run count. These are simulated results for fictional data.

To reproduce the table, run `cargo test --locked -p cli --test fieldsite`. To inspect the same calculation yourself, set `folder` to the temporary data folder printed by `./start field`. Run the command once before saving the new estimate and again after saving it.

```sh
./target/debug/rehearsal --data "$folder" simulate cedar-ridge \
  fieldsite/upload_now fieldsite/batch_later fieldsite/check_signal fieldsite/hold \
  --seed 17 --runs 40 --max 40 --wait 60
```

## Adapt this example

Ask your agent to copy [the data-only pack](../integrations/examples/fieldsite/) under a new name. For example, a print shop needs to finish a poster run before pickup.

| Edit | Cedar Ridge | Print shop |
|---|---|---|
| [Kind and events](../integrations/examples/fieldsite/kinds/station.yaml) | Station, upload started, data received | Press, job started, posters ready |
| [Behavior](../integrations/examples/fieldsite/behaviours/transfer.yaml) | Hours per upload | Hours per batch |
| [Choices](../integrations/examples/fieldsite/choices/) | Start now, check first, delay, skip | Start now, proof first, batch, skip |
| [Question](../integrations/examples/fieldsite/questions/arrived.yaml) | Receipt within six hours | Posters ready within four hours |

Keep the same namespace throughout the new files and update the manifest. Preserve the choice that injects a `question` event and the choice with `change: nothing` for the advisor. Make the kind’s numeric `estimate` attribute and behavior’s `reads` agree.

The sample intake starts at 2.5–7.5 hours with a best estimate of four. Intake pads each end by 10% of the width. This gives the same 2–8 bounds as the pack’s initial assumptions. Correcting the best estimate moves the simulated center. The spread still comes from the behavior file. Changing that spread requires an updated pack and replay.

Update the [invented events and expected readings](../integrations/examples/fieldsite/fixtures/) and regenerate the expected run using the kernel’s `run_set` and `log_bytes`. The [fixture builder in the forms tests](../crates/forms/tests/pack.rs) shows how to compute the log for a chosen pack. Check that **World → Model settings → Packs** shows **Runs**, meaning the seeded run reproduced and the fixture checks passed. A real installation needs its own evidence before it earns a measured track record.
