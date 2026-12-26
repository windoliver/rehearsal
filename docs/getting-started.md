# Rehearsal walkthroughs

Rehearsal helps you understand people, projects and other things you track, notice changes and compare decisions. It runs locally.

## Quickstart

In this repository, type `/rehearsal` in Claude Code or `$rehearsal` in Codex. The agent says which of your mail, chat and calendar sources are connected and asks which to set up. It shows what it would save before saving it. [Import a source and extend the map](import-and-extend.md) · [See the commands](../integrations/README.md#commands)

[![Today lets you describe a decision, bring in a conversation or try a sample.](media/demos/first-decision.png)](media/demos/README.md)

<details>
<summary>What happens after I ask?</summary>

The agent checks the [build tools](#build-tools), builds the app and opens your local folder in **Today**. Each launch from source runs npm ci, builds the web app and asks Cargo to rebuild the binary. Cargo reuses unchanged Rust dependencies. The tour skips these builds. On first launch, step through [How Rehearsal thinks](tour.html#thinking) to see an invented upload forecast change. After intake, [Today → For you](tour.html#review/9) shows [your activity and one suggested next step](model-coverage.md#your-own-activity). A new folder has built-in models for people, teams, meetings, projects, money and deliveries. It starts with no personal records.

1. **Connect your sources.** Pick up to five people or channels in the mail, chat or calendar your agent can already read. You can also share a file, an exported chat or relevant messages from this chat.
2. **Review in World.** Add or ignore suggested people and projects. Select a person to see the exchange, how often they wrote back to you, what they share with others and dated excerpts. Check the suggested observation or edit it in place.
3. **Compare choices, then rehearse.** Pick a decision found in your records or describe your own. Compare sending now, asking first and waiting. The first simulation uses [default reply and delay assumptions](../packs/people/behaviours/reply_assumed.yaml). You can inspect the runs even when the evidence is too thin to recommend a choice.

The [project skill](../integrations/skills/rehearsal/SKILL.md) needs no separate plugin, model key or MCP setup. You can also open [Start with an agent](tour.html#start) from a local checkout or choose **Start with an agent** on a fresh Today screen. Review the request in your agent before sending it.

[Use an existing connector](#use-a-connector-you-already-have) · [Add a thing and draw a link](#draw-the-relationship) · [Check forecast accuracy](#did-the-forecasts-get-better)

</details>

### Explore the knowledge map

Ask **“Open the Rehearsal knowledge map with sample data”** or run `./start map`. It opens on Maya. Select **Walk through** to follow the original exchange, the model’s assumptions, and the simulated results. Choose **Open a run** to see one possible path.

**World** opens on the whole map, with one circle for each kind of thing you track. A circle with more inside is larger. Choose one to see the people, projects or things inside. Those faded at the edge belong to other groups and link into this one. Choose one of them to see everything attached to it, by type, with the total of each. **Show all** lists the rest. Press Escape or click the background to go up one level, or use the path above the map, such as **Map › person › Maya**. In a world of twelve things or fewer, the map draws each one by name, with no circles, and the path is **Map › Maya**. The search finds people, projects, groups and topics.

[![Maya’s knowledge map with a stated observation, the Cedar project and a comparison.](../web/shots/live/knowledge-map-light.png)](tour.html#review/8)

Blue nodes come from your records: who works on what, and who shares a topic. Around one person, what they work on is drawn first. Orange nodes and links come from the model. A link you confirmed is solid, and a draft is dashed until you confirm it. Green nodes show the decision and results. Choose a link to see what it means, how it is known and the records behind it. Under **More views**, **Filter links** sets which links are drawn and **Model links** hides or shows yours with one press. Neither changes a simulation. Select **Cedar** to see the two messages in its approved survey thread. [Connect a project to a thread](import-and-extend.md#attach-a-thread-to-a-project).

**Keep a decision with its project.** Tell your agent “Compare how to ask Maya about section two and file the decision under Cedar.” For a project and person already in your folder, the command is `rehearsal recommend "Should I ask Maya to review section two?" --about maya --project cedar`. Maya is the person in the comparison. Cedar is the heading in your weekly status note after you choose. Rehearsal sends nothing.

**Why did this rank first?** The map weighs open decisions, requests, forecasts, recent records and the strength of confirmed dependencies at either end of an arrow. A dependency on something adds more when what depends on it ranks high itself. Sharing a record alone adds no dependency weight. A mark on the map grows with its score. Open **How importance works** above the map for the weights and the limits. In `./start case`, one source supports the hypothesis and another challenges it. Both links raise the hypothesis’s rank. Citing a source doesn’t raise the source’s rank. The rank helps you decide what to inspect first. It says nothing about whether the hypothesis is true.

Search for **Packing time** to explore the supplier’s effect on an estimate. From a comparison, choose **Open map** to return to the map.

### Understand one subject or review a change

> Show me what we know about Cedar Mill, what changed and what matters for the next delivery. Cite the sources, flag assumptions and suggest one next step. Skip simulation.

- **World → Found in your records.** Besides recurring names, it lists two people or things on three or more records with no link, subjects and files that recur, whatever much rests on with nothing said lately, and two people who each write about the same subject, channel or document with no record between them in 60 days. Each is worth a look and is not a fact. **Look** opens the records behind it. Drafting adds nothing until you confirm.
- **World → open a card.** Set **My goal** to change the advice. Open **How this is modeled** for the active method, inputs and limits. Correct a statement, estimate or outgoing connection from the card.
- **Today → What changed.** In the sample folder, paste `Packing time: 25 minutes per crate` as a record in **Sources**. Review the proposed change from 20. Try a new record with 39 to see an alert outside the range. Acknowledging the alert leaves the estimate alone.
- **World → Methods.** Give your agent an article or policy. Check the extracted points against their passages and edit the suggested mapping before accepting. Points are grouped by source, chapter and section. An accepted point lists the decisions where you ticked it, with each outcome and its Ledger row. On the map, **Guides** draws a guide’s accepted points and what each is tied to. In an eligible comparison, use **Change goal** to rerun the choices against a different outcome.

[Which models are active, what is missing and how feedback works](model-coverage.md)

### Try the demo first

[![Maya hears about a delay from someone else. The clock rewinds to your unsent draft. Who do you tell first?](media/rehearsal.gif)](media/rehearsal.mp4)

[Watch Before Monday · 52 seconds](media/rehearsal.mp4) · [Read the story](media/README.md) · [Play Monday offline](monday.html)

Maya and the results are fictional. The video shows example replies from the preview. The standard build lets you practise a draft and check past messages. It never sends the draft. Recording a choice never moves money.

> Start the Rehearsal demo. Open it in my browser and walk me through Maya’s decision using only the example data.

The demo uses a separate temporary folder and two invented messages. You can ask the agent to stop it at any time.

**Just looking?** Ask “Open the Rehearsal tour” or open [docs/tour.html](tour.html) from the checkout. The seven stories, [interactive map](tour.html#loop) and command guide work offline, with no build.

### Replay a recording in the app

Ask your agent **“Run the guided personal example from the demo gallery.”** The [gallery](media/demos/README.md) lists the command for each story.

- **Explore freely** with `./start demo`. It opens Maya’s two-message example. Change a choice or inspect the map at your own pace. The folder stays open.
- **Watch a guided replay** with `./start replay personal`. A script opens Chromium and walks through all four invented conversations, seven sent messages and one choice. It closes the temporary example when finished. The [build tools](#build-tools) are required. The launcher installs Playwright Chromium if needed.
- **Compare the runs** with the [recordings](media/demos/README.md). In this checkout, the isolated Maya example shows a 49% tie for every seed: the 50% reply chance it starts from, less the 2.1% of replies that come after two days. The recordings show 45%, a share of 40 runs from before that figure was worked out. The field example repeats 57 on-time uploads in 80 runs when starting now. Personal decisions draw a new sample. The 80% interval describes uncertainty in one estimate. It does not promise where a second estimate will land. A clear simulated lead can still lack the scored history required for a recommendation.

The guided chat uses stored sample replies. Your own folder needs a connected model and a successful reliability check to simulate personal replies. Without those, you can still draft and inspect evidence.

### Maya’s decision

1. In **Today**, find Maya’s review request and choose **Compare choices**. A new folder has no track record, so the app can hold back a recommendation. You can still compare.
2. In **Compare**, read the reply question and its range. Sending now and asking first use the same reply model, so an exact tie tells you the model cannot distinguish those options. Choose **Open the runs** to follow one possible outcome. Return to **Compare choices**.
3. Select **Send them the message now**, then **Rehearse**. Try “Could you review section two by Friday?” Choose **Ask about Maya** and ask “What did Maya say about the river survey?” Read her message from `demo-mail`. Choose **Back to draft**, then **Practise draft**. Read the share of runs with a reply and the median wait among replies. The plan suggests checking in at the end of the two-day window. Personal replies require a connected model and a current fidelity pass.
4. Return to **Compare choices**. When the runs finish, choose **I’m taking this** on that same option. Find Maya’s open two-day forecast in **Ledger**. The draft stays local.

[![One captured simulation. Both message options tie at 45% of runs with a reply. The recommendation is held back.](../web/shots/live/tour-compare-light.png)](tour.html#review/2)

Both messages got a reply in 18 of 40 simulated runs. The demo repeats those draws so you can check the recording. Your own comparisons use fresh draws.

### Try another story

**[Practise a live chat · 28s](media/demos/chat.md)** shows a simulated reply and a follow-up. Open a person’s card and choose **Rehearse**. Use **Ask about** for past messages or **Talk to** for private practice. [Chat commands and model requirements](../integrations/README.md#practise-a-conversation)

Try [a custom field station](custom-scenario.md) with `./start field`, or [an approved sequence of new messages](connector-watch.md). For a supplier update that is already waiting for review, run `./start updates`. Open **Packing time** in Today. The source reports 25 minutes per crate. Confirm the estimate or enter a correction and inspect the change log.


| Ask your agent | What to look for |
|---|---|
| [Show me how Cedar Mill affects packing time.](tour.html#world) | **World** links a supplier to an estimate. Open either end of the arrow. Try a new kind, a number or a relationship with **Add something**. |
| [Compare ordering boxes today with waiting a week.](../web/README.md#try-a-delivery-simulation) | A quoted order gives four options. Compare the share of runs that arrive within 14 days, then open a run to see what happened. |
| [Show me how an unanswered request surfaces.](tour.html#evidence) | **Sources** shows imports and read access. **Today** groups suggestions and commitments. A controlled mail replay shows how later evidence corrects a score or citation. |
| [Start the calibration demo.](tour.html#calibration) | **Ledger** compares three months of reply forecasts. See an improvement, then spot a change that the overall reply rate hides. |
| [Help me test a new review policy.](tour.html#policy) | **World → Methods** separates a policy from what actually happened. Review each draft, edit a belief on Maya’s card and inspect its change log. |
| [Show me the cash buffer example.](tour.html#money) | A replay compares 500 paths per choice and checks a later statement. No live bank account is used. |
| [Show me the commands.](tour.html#commands) | The guide groups every public command by task. It marks optional downloads and settings separately. |

[![Cedar Mill points to Packing time. The proposed link increases delay and has strong stated influence.](../web/shots/live/tour-graph-light.png)](tour.html#world/3)

### Did the forecasts get better?

Ask **“Start the calibration demo”** or run `./start calibration`. This opens **Ledger** in a fresh folder with 180 scored forecasts from invented mail. The app calculates the adjustments and scores. No mailbox connection is needed.

1. Select **Sep 2026**. Maya and Dan reply to 60% and 40% of requests. The model expected 90% and 10%.
2. Select **Oct 2026**. The weekly adjustment uses earlier results. The new forecasts are 59.4% and 40.6%. The original forecasts stay on record.
3. Select **Nov 2026**. The reply rates shift to 30% and 70%. The overall rate is still 50%, but calibration error jumps from 0.6 to 29.7 percentage points. Check both groups before relying on the forecast.

[![October’s forecasts are close to the observed reply rates. The monthly rows show the error falling and then rising again.](../web/shots/live/calibration-oct-light.png)](tour.html#calibration/2)

[Walk through the three months offline](tour.html#calibration) · [How the scores are calculated](../web/README.md#calibration-over-time)

### When Rehearsal needs better evidence

When your words name options that the simulation plays as one choice, or cannot play, **Compare** says so first and shows no number: it has nothing to tell them apart. It also names an option, or your next meeting, that falls on days the person wrote they are away. It judges neither option.

On Compare, **What would change the ranking** lists what the comparison rests on that is not yet observed: the estimate, whom it is about, what would settle it and the dates that count. An input that could change the lead comes first. **Next step** in **Behind this comparison** asks for what the first one needs. An input that cannot change the lead is listed apart and never suggested. On an entity's card, **What to check → Next step** suggests one useful input when its starting assumptions are weak.

- **Check one conversation** opens a draft for Claude Code or Codex. Compare a similar request and reply in Gmail, Outlook, Slack or a transcript. Look for the date, deadline and actual response. A common starting rule can still give two actions the same result.
- **Check a measurement** asks for a dated value with units. Compare it with the assumed range before revising it.
- **Review a source** looks for a counterexample. Try `./start case` to [trace both sides of a hypothesis](public-decisions.md).

Opening a suggestion does not read a connector. Select the source, check the scope and approve the import in your own folder. You can also choose **Skip this** and keep the uncertainty visible. It stays skipped when the comparison runs again, until you choose **Look for it again**.

### Use a connector you already have

In **Sources → Use a connector in Claude Code or Codex**, copy the request or tell your agent what you want.

> Use my existing Gmail connection. Show me the account, folder and search before reading. Import only the last seven days of messages with [reviewer’s email] about [project] into my own Rehearsal folder. Draft the reviewer and project in World. After I confirm them, propose a Reviews link.

The agent reads through its approved account and hands selected records to local storage. A one-time import needs no second sign-in to Rehearsal. Check the imported count in **Sources**. The demo uses [two invented messages](../integrations/examples/cedar-review.json) instead of connecting to an account. [Connector access and limits](../integrations/README.md#use-an-existing-connector)

### Try a transcript without a connector

In **Sources**, paste [this invented transcript](../integrations/examples/cedar-conversation.txt) outside a text field or choose the .txt file with **Add a source**. Choose **record** if prompted. Open **Review in World**, add Maya and Eli, and select Maya. Both appeared in one document. You can inspect exactly what each said.

[![Maya’s conversation, the source excerpts and a suggested comparison.](../web/shots/live/source-profile-light.png)](tour.html#start)

Local discovery uses repeated sender IDs, both sides of a direct exchange and repeated `Name: speech` lines in plain text. Speaker names stay local to that transcript. An imported date is the filing date. For free-form notes, ambiguous names or a proposed project link, let your agent use the selected evidence to draft a model. Only confirmed links enter the model. A shared record alone never changes the simulation.

### Draw the relationship

You can start with a sentence, even without a connector. Try this in the demo.

> In World, define a supplier type and add Valley Box as a supplier. It ships boxes to us. Show me the drafts, then help me link Valley Box to Packing time with “Adds delay”. Mark the effect as an assumption.

To do the same by hand, follow these steps.

1. In **World → Add something**, choose **A person** or **A project or thing**. For a new category, create **A kind of thing** first, such as `supplier`.
2. Choose **Save draft**, review the details, then **Confirm**. Once the kind is ready, choose **A project or thing**, name it **Valley Box**, select `yours/supplier` and confirm its draft. Each one you confirm appears as a node.
3. Choose **A link**. Set **From** to Valley Box, **To** to Packing time and **Name** to Adds delay. Answer whether Valley Box helps or slows Packing time and how strongly, then review and confirm. Select a node or either name below the graph to inspect its card.

A link records your interpretation. Simulation also needs compatible behaviours, choices and a measurable outcome. [Walk through a custom type and link](tour.html#world)

### Where your data lives

The [launcher](../start) runs as `./start` for personal use and `./start demo` for Maya’s example. To add someone yourself, choose **Today → Add a person**, say who they are and where they write from, **Save draft**, review and **Confirm**.

- **Data stays separate.** Each demo uses a new temporary directory. Normal startup uses `REHEARSAL_HOME` or `~/Rehearsal`. If that default is a Git checkout, the launcher uses `~/.rehearsal` instead. For direct CLI commands, pass `--data` with the printed folder. Closing a tab leaves the server running. Ask the agent to stop the demo or use the printed `down` command. Stopping preserves the folder.
- **Stay current.** `./start` brings your checkout up to `main` before it builds, when the checkout is on `main` and has nothing of your own. On another branch, or with changes of your own, it builds what you have and says when `main` is ahead. `./start update` brings `main` in without starting, and `./start check` only says how far it has moved. `./start` replaces a server that an older copy started. If the new build changes how the data is kept, it first copies the database to `snapshots/` in your data folder.
- **Use care with personal records.** The app keeps the data key in your system keychain. The launcher captures startup output, so it cannot display your recovery phrase. Today shows it instead, until you press **I wrote it down**. You can also run the full command printed by the launcher or shown in Sources in your own private terminal to reveal it once. Save it privately. Keep it out of chats and screenshots. Ledger CSV exports forecasts and corrections only.
- **Imports are optional.** For the [sample mailbox](../crates/server/tests/fixtures/mail/first.mbox), enter `sam@example.com` under **Your email addresses**, then select **Export file → Add a source**. Expect two records. Automatic mail forecasts also need a compatible reply question and matching recipient. The bundled people pack supports the decision example above. [How the controlled mail replay works](../web/README.md#live-browser-example).

## Linux without a system keychain

Before the first launch, choose a private key directory outside the repository and data folder. Keep it separate from data backups. Anyone with that key and a copy of the data can read the folder.

```sh
export REHEARSAL_KEYCHAIN="$HOME/.local/share/rehearsal-keys"
mkdir -p "$REHEARSAL_KEYCHAIN"
chmod 700 "$REHEARSAL_KEYCHAIN"
./start
```

Use the same environment variable for later launches, recovery and agent sessions. For an existing folder, changing the key location does not move its key.

## Build tools

To skip the build, [install the released binary](install.md). For a source build on macOS or Linux, use Bash, Rust with Cargo (workspace minimum 1.89), a C/C++ toolchain and linker, and Node.js with npm (20.19+ on Node 20 or 22.12+). The launcher installs locked project dependencies and builds the screens before Cargo embeds them. The tour only needs a browser and the checkout.

<details>
<summary>Manual build, private sign-in and troubleshooting</summary>

Run from the repository root.

```sh
npm --prefix web ci
npm --prefix web run build
cargo build --locked -p cli
demo=$(mktemp -d)
./target/debug/rehearsal --data "$demo" up
./target/debug/rehearsal --data "$demo" status
```

This manual route starts an empty folder. Open the private **Open the screens** link in your own browser. Keep it out of chats and logs. If the launcher could not open a browser, use the fallback command it printed in a private terminal. A bare server address cannot sign you in.

If the screens are missing or old, stop that folder’s server, build the web files first and start the new binary. `up` reuses an existing server for the same folder.

```sh
./target/debug/rehearsal --data "$demo" down
```

</details>

<details>
<summary>More about the screens</summary>

On **Today**, write what happened in your own words under **What happened today?** and choose **Find people and decisions**. Review the people, projects, links and decisions it found before anything is saved. Once somebody is in **World**, **Describe what happened** opens the same box. Select a person, project or account there to see editable examples. In **Compare**, open **How to read these numbers** for help with the chart. In **Rehearse**, use **Ask about** to check past messages. Choose **Back to draft** to keep the evidence in view while editing.

[Explore all eight screens](../web/README.md#fixture-preview) · [See light and dark themes](../web/README.md#screenshots) · [Read the design](design.html)

</details>

## Verify locally

Install Playwright Chromium with `npx --prefix web playwright install chromium` after the build. The model checks need Python 3, Java 11+ and the [verified TLA+ tools](../spec/README.md). Run `./preflight` for the workspace, browser tests and 46 model checks. Tests use invented data and recorded responses. No live accounts or paid calls are needed.

See the [screen guide](../web/README.md), [design](design.html), [build rules](../CLAUDE.md) and [open issues](https://github.com/windoliver/rehearsal/issues). The roadmap runs through [Contract](https://github.com/windoliver/rehearsal/issues/1), [Parts](https://github.com/windoliver/rehearsal/issues/2), [Loop](https://github.com/windoliver/rehearsal/issues/3), [Model](https://github.com/windoliver/rehearsal/issues/4), [Decide](https://github.com/windoliver/rehearsal/issues/5), [Fields](https://github.com/windoliver/rehearsal/issues/6) and [Reach](https://github.com/windoliver/rehearsal/issues/7).
