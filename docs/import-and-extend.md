# Import a source and extend your world

Your **world** is a map of people, projects, places and measurements. Give your agent one source and a goal. It can draft the map for you.

[Start with your data](#start-with-one-source) · [Try the sample](#add-a-second-station) · [Change the model](#change-the-model)

## Start with one source

Type `/rehearsal` in Claude Code or `$rehearsal` in Codex in this repository. On a first run, the agent says which sources are connected and asks which to set up. If you already described something relevant in this chat, it offers your words as a source too. Review the excerpts before saving. For an earlier chat, resume it or select [one saved session](../integrations/README.md#use-a-local-agent-session). Rehearsal never scans your chat history.

You can also choose a different source.

> I want to finish by Friday. Use only this brief. Find the reviewers, their requests and possible delays. Preview the cards and links before saving. Show me the map and suggest one decision.

1. **Choose a source.** Share a file or one Gmail, Outlook or Slack thread. The agent checks for an [existing connection](../integrations/README.md#use-an-existing-connector) and asks before reading or importing. If needed, connect in **Sources** or share an export. [Ongoing updates](connector-watch.md) are optional.
2. **Review the draft.** Check the import receipt in **Sources**. In **World**, confirm, correct or skip suggested people and projects. Ask to see the passage behind each link. Two names in one message alone don’t establish influence.
3. **Inspect a card.** In [World → Knowledge map](media/demos/map.md), search for a confirmed name and open its card. Check **What we know**, **What we assume** and **How this is modeled**. Set **My goal** for a suggested next step.
4. **Compare when ready.** The agent suggests a comparison if a model fits. Use **Compare choices** when offered. A result can be a tie or a withheld recommendation. If another source could change the answer, the agent explains why. You can skip it.

## Choose the right import

| Input | Claude Code | Codex | What to review |
|---|---|---|---|
| Current chat | `/rehearsal session` | `$rehearsal session` | Your own statements and dates |
| Saved chat | `/rehearsal session chat.jsonl` | `$rehearsal session chat.jsonl` | Up to 12 recent user messages |
| Notes or transcript | `/rehearsal intake notes.txt` | `$rehearsal intake notes.txt` | Evidence and proposed cards |
| [World file](custom-scenario.md#bring-your-own-context) | `/rehearsal world world.json` | `$rehearsal world world.json` | Types, estimates and arrows before applying the whole file |
| Policy or guide | `/rehearsal method guide.txt` | `$rehearsal method guide.txt` | Source passages and proposed uses in **Methods** |

The agent can write the JSON. Keep the original records as evidence. To extend a world, stay in the same folder, include only new entries and reuse existing IDs in links.

## Attach a thread to a project

> Connect the survey thread I approved to the Cedar project. Show me the matching account and thread before saving. Then show me the messages on Cedar’s card.

The agent can preview a [small world file](../integrations/examples/cedar-thread.json) with `rehearsal intake import FILE` and apply it after approval with `rehearsal intake import FILE --apply`. The project, source, account and exact thread or channel identifier must match. This uses records already in the folder. It grants no new connector access.

In `./start map`, select **Cedar** beside Maya. Both messages count toward the project. The arrow’s effect on the model remains an assumption. To detach a thread, preview the same entry with `"remove": true`. The original messages stay in Sources.

## Add a second station

Can Harbor Point upload a survey before the relay closes? [Watch the original station demo](media/demos/field.md) or try the steps below with invented data. Keep using the same chat.

1. Send `/rehearsal field` or `$rehearsal field`. The separate demo folder already contains [Cedar Ridge and North Relay](../integrations/examples/fieldsite-world.json), a [field guide](../integrations/examples/fieldsite-guide.txt) and the station model.
2. Preview the [extension](../integrations/examples/fieldsite-extension.json) with the command for your agent.

   **Claude Code**
   ```text
   /rehearsal world integrations/examples/fieldsite-extension.json
   ```

   **Codex**
   ```text
   $rehearsal world integrations/examples/fieldsite-extension.json
   ```

3. Check for **one new station**, **five hours per upload** and **North Relay → Harbor Point**. The extension reuses the existing `north-relay` ID. If correct, say **“Apply this preview in the same field demo. Show me North Relay on the map.”**
4. In the app, enter `/context north-relay`. Select **Harbor Point** to inspect the arrow. Choose **Show Harbor Point** and open its card to see which measurement would improve the estimate.

![North Relay connects to both Cedar Ridge and Harbor Point. The selected delay is marked as a model assumption.](../web/shots/live/field-extension-light.png)

> Compare Harbor Point’s four choices using seed 17 and 40 runs per choice. How often does the survey arrive within six hours? Explain what the relay link changes.

| Simulated arrivals within six hours | Upload now | Check signal first | Wait three hours | Skip |
|---|---:|---:|---:|---:|
| [Harbor Point](../crates/cli/tests/fieldsite.rs) | 18 of 40 | 17 of 40 | 6 of 40 | 0 of 40 |

One extra success is too little to call a winner. The model uses the station’s estimate. The arrow records a suspected delay. Modeling competition for the relay would require a queueing rule.

<details>
<summary>Reproduce these results in the terminal</summary>

Set `folder` to the field demo’s data folder after applying the extension. Run from the repository root.

```sh
./target/debug/rehearsal --data "$folder" simulate harbor-point \
  fieldsite/upload_now fieldsite/batch_later fieldsite/check_signal fieldsite/hold \
  --seed 17 --runs 40 --max 40 --wait 90 --json
```

</details>

## Change the model

| Goal | What to ask your agent |
|---|---|
| [Add a type, entity and link](getting-started.md#draw-the-relationship) | “Define Supplier, add Valley Box as a supplier and link it to my existing Packing time estimate. Label assumptions.” |
| [Correct an estimate](media/demos/feedback.md) | “Compare this dated log with the saved estimate. Show me the change before updating the card. Replay with the same seed.” |
| [Test a hypothesis](media/demos/hypothesis.md) | “Does checking the signal help? Find evidence for and against it. Tell me what to measure.” |
| [Adapt a simulation pack](custom-scenario.md#adapt-this-example) | “Model queue time from the relay log. Show the inputs, missing rules, choices and how we’ll test the outcome.” |

**If the import fails**, check the folder and installed model first. The example needs the `fieldsite/station` type. For duplicate cards, remove existing entries from the proposed file and preview again. To change a saved value or arrow, use **Review estimate** or **Review connections** on its card.
