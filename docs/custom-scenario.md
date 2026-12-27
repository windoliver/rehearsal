# Six hours at Cedar Ridge

A remote survey station has six hours of relay access left. Upload now, or wait for the next batch of samples? A signal check takes an hour. Skipping this window leaves the data at the station.

Give Claude Code or Codex this request in the repository.

> Start the Cedar Ridge demo. Show me the relay map, the guide and what the model actually uses. Compare all four choices and try the seven-hour log. Ask before accepting guidance or changing the estimate.

## Follow the decision

[Watch one upload cross the mountains · 28s](media/demos/relay.md). Open **Why the runs split**. Each square is a completed run. Blue means the survey arrived on time. Open **Runs** and choose **Replay run** to follow a single upload. The highlighted step and the picture move together.

`./start field` opens an isolated demo with the [invented world](../integrations/examples/fieldsite-world.json), [field guide](../integrations/examples/fieldsite-guide.txt) and [station pack](../integrations/examples/fieldsite/pack.yaml). The [offline tour](tour.html#thinking) shows the same story.

1. **Inspect the link.** In **World**, select **North Relay** on Cedar Ridge’s map. The team suspects a shared link adds delay. The arrow is their assumption. Ask for queue times before modeling that effect.
2. **Check the guide.** In **Methods**, select the signal-check move. Read **Source passage**. To try it, choose **Edit mapping → Pack template → fieldsite/check_signal → Accept**. Leave the claim about faster transfers open.
3. **Compare.** In **Today → Compare choices**, choose **Ask for a signal check** and read **What your guides suggest here**. The method appears only for the matching choice. Leave it unchecked unless it informed your decision. Open a run to see when the survey starts and whether a receipt arrives in time.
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

A `thing` or `number` can also have an `identifiers` array. For example, include these statements in a `work/project` entry.

```json
{
  "identifiers": [
    {"field": "channel_id", "value": "C-harbor", "source": "team-chat", "account_id": "sam@example.invalid"},
    {"field": "series", "value": "Harbor billing sync", "source": "calendar", "account_id": "sam@example.invalid"}
  ]
}
```

Use the exact `source` and `account_id` from the import. Omit `account_id` only for records without an account. The confirmation date and source appear on the card. If two cards claim the same field and value within an account, it matches neither.

The work pack also accepts `thread_id`, `tracker_id`, `file_address` (document title or attachment name) and `link_address` (full address). Other kinds accept the fields their pack declares. For a calendar with no series ID, use the full meeting title.

In **World → Found in your records**, choose **Look** to review the records behind a suggested thread, chat channel or file name. Check the source and account, choose who or what it belongs to, then select **Confirm thread** (or **Confirm chat channel**, and so on). You can also add or remove them on the card under **Matched in records by**. Removing one leaves the original records intact.

You can search for a confirmed value with `rehearsal map find C-harbor`. Use `rehearsal map about <entity> --json` to see the confirmation dates on the identifiers listed among the key statements.

Work pack 0.1.1 added these project fields and 0.1.3 adds `work/document`. Upgrade an older folder from the repository root with `rehearsal --data "$folder" pack add packs/work`.

### Draft what stored records name

An agent can draft the projects, teams, meetings and documents that records already in the folder name, and a status a record states. Take the record IDs from the import receipt or from `map … --json`.

```json
{
  "things": [{
    "kind": "project",
    "name": "Harbor billing migration",
    "summary": "Harbor billing migration moves every invoice to the new ledger.",
    "records": [
      {"record": "<record-id>", "excerpt": "Harbor billing migration moves every invoice"},
      {"record": "<record-id>", "excerpt": "Harbor billing migration is blocked"}
    ],
    "identifiers": [{"field": "channel_id", "value": "C-harbor"}]
  }],
  "statuses": [{
    "about": "Harbor billing migration", "status": "blocked",
    "record": "<record-id>", "excerpt": "Harbor billing migration is blocked on the key rotation."
  }]
}
```

Run `rehearsal --data "$folder" intake draft drafts.json`, or use the MCP tool `draft_things`. Copy the name, summary and every excerpt exactly. Each thing needs two records. One draft that does not match its records refuses the file. A hand-in takes up to ten things and ten statuses. People are proposed from their addresses, so they are not drafted here. A status can be about a person in World: put what they are working on in `status`, in words copied from the excerpt, up to 120 characters. Their card and **Today** show it at once with its record, and **Not right** on the card takes it back. Add `"unsure": true` when the record leaves room for doubt, and World asks the user instead.

An `insights` list says what the records add up to, in your own words: how somebody works, what they are after now, where a project stands, how two of them relate. Each names a `topic`, one or two sentences in `says`, up to 40 characters in `short` for the map, and two or more records with the words that show it. It shows at once on the card, on the map and beside a decision, and takes the place of the last one on its topic. **Not right** on the card takes it back. The [guide for agents](../integrations/claude/skills/sync/SKILL.md#what-the-records-add-up-to) has the topics and an example.

Review the drafts in **World → Found in your records**. **Look** opens the records, **Add** puts the thing in World with its identifiers, and **Ignore** stops it from being drafted again. A draft whose name is like an entity’s is under **The same thing twice?** instead, and waits for **Same thing**, **Part of** or **Different**. A status waits under **Is this right?** once its thing is in World. Confirming it adds a dated line to the card and changes no forecast.

The preview lists a new name under `duplicates` when it may be something you already have: the same kind, and a name that is equal once case, punctuation and its own trailing acronym (such as HBM) are removed, or one name inside the other. Harbor billing and Harbor billing migration are such a pair. People are left out, because two people can share a name. Each pair comes with three choices. Copy one into a `duplicates` array in the file. `--apply` waits until every pair has one.

```json
{
  "duplicates": [
    {"entity": "harbor-billing", "same_as": "harbor-billing-migration"}
  ]
}
```

| Choice | Field | What it does |
|---|---|---|
| Same thing | `same_as` | Merges `entity` into the other one. The card keeps the other name, and has the identifiers and records of both. |
| Part of | `part_of` | Adds a confirmed link from `entity` labelled “part of”. It starts as a weak push up. Change that on the card. |
| Different | `different_from` | Keeps both, and does not ask about the pair again. |

Swap the two IDs to keep the other name, or to reverse a part. Undo a merge in **World → Found in your records**. A draft is checked the same way. `rehearsal intake list` shows what it may be, and `rehearsal intake same`, `part-of` or `different` with the pair’s ID takes the choice.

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

The behavior’s `measure` names its estimate on the card, in Compare and in the ranking note. Write what it measures, such as `Upload time`. When the card has its own description, such as “Hours per upload”, that name is used instead.

The sample intake starts at 2.5–7.5 hours with a best estimate of four. Intake pads each end by 10% of the width. This gives the same 2–8 bounds as the pack’s initial assumptions. Correcting the best estimate moves the simulated center. The spread still comes from the behavior file. Changing that spread requires an updated pack and replay.

A pack can also name up to three futures for a kind, each in its own file in `futures/`. A future lists up to four changes the pack already allows. Each change sets an input a behavior declares `settable`, or puts a declared event on the clock. Rehearsal leaves out a future that names anything else and says why under **Other futures** in Compare. An optional `sign` names a trigger about the same kind. When that trigger raises a decision, Today says which future it points to.

```yaml
future: fieldsite/storm
for: fieldsite/station
about: A storm keeps the operator checking the signal
changes:
  - inject: {event: fieldsite/question, after: 2h}
```

Update the [invented events and expected readings](../integrations/examples/fieldsite/fixtures/) and regenerate the expected run using the kernel’s `run_set` and `log_bytes`. The [fixture builder in the forms tests](../crates/forms/tests/pack.rs) shows how to compute the log for a chosen pack. Check that **World → Model settings → Packs** shows **Runs**, meaning the seeded run reproduced and the fixture checks passed. A real installation needs its own evidence before it earns a measured track record.
