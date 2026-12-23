# What can Rehearsal know, predict and revise?

Start with the question you want answered. A supplier, location, event or constraint can be useful on a card even when there is no way to predict its behavior yet.

**Source → card → assumption → decision → recorded outcome → review**

For a question about one subject, stop at the card. For a forecast, check the outcome, deadline, options and how a later record could settle it.

## Read a result in plain language

- **What we know** comes from a record. Maya asked for one section at a time on this occasion.
- **What we assume** is open to correction. The default model starts with a 50% chance of a reply. That number is a starting point, separate from Maya’s measured history.
- **Why this method** depends on the question. Rules calculate dates or totals. Estimates fill gaps. Models trained on examples must prove useful against recorded outcomes before replacing a starting estimate. Optional generated replies are for practice.
- **What to check** is the uncertainty that matters. A reply within two days could be a refusal. Would that meet your goal?
- **Next step** is a suggestion. Inspect the source and adjust an estimate or try a different goal. Only you decide what to do.

In Compare, each option is tried repeatedly. Without scored history, 60% means the outcome occurred in 60 of every 100 runs on average. When past outcomes help adjust that share, the original result appears beside it. The 80% interval shows uncertainty in the estimate. A narrow interval cannot rescue a mistaken assumption. Older runs may lack a saved starting delay.

**How can two ranges overlap and one choice still lead?** Imagine trying both routes on the same rainy days. Both take longer in the rain. One can still be faster on each day. The bars describe each route separately. Rehearsal compares the top two choices on each matching run.

- Every 40 runs, up to 200, the simulator checks a 99% interval for the average difference in weighted scores. If it stays above zero, the order is clear in this model. If every pair scores alike, it stops with a tie. Other close results stay unresolved at the cap.
- The check measures variation in the simulation. It gives no guarantee about a real person or a future outcome. A recommendation still needs at least 30 scored forecasts that beat their baselines and a lead that survives the sensitivity checks. [See the calculation](ODD.md)

Four details help interpret a comparison.

- **A unanimous result still has uncertainty.** If all 40 runs succeed, the share is 100% and the 80% interval is about 94–100%. Rehearsal uses a [continuity-corrected Wilson interval](../crates/stats/src/resample.rs) when every run agrees. For a single choice with the default run budget it tries another batch before stopping. Other results use resampling.
- **A sensitivity check tests the assumption you saved.** Change Cedar Ridge’s best upload time from four to seven hours. The next comparison tests the card’s low and high bounds against seven. The older comparison still uses four. The [pack controls variation around each value](custom-scenario.md).
- **A future changes the kind of day, not one number.** A pack's `futures/` folder, or **Name a future** in Compare, names up to three futures for a kind. Each is up to four changes the pack already allows: an input a behavior declares `settable`, or a declared event. Compare plays the same choices under each future only when you ask, with the comparison's seed and run counts and no sensitivity runs. Each future gets one row: the lead holds, or it changes to another choice. A future can name a trigger as its early sign. When that trigger raises a decision, Today names the future. A future changes no share, ranking or recommendation of the comparison.
- **Reply time only describes replies.** If 17 of 40 runs get a reply, the share is 42.5%. The median wait uses those 17 replies. A linked rehearsal reuses the completed timing comparison when it contains no voice output. Standalone practice works the same figures out from your starting estimate. Another timing model is played over 20 runs, and the label says so. The plan uses the reply window to suggest when to check back.

[Walk through the station example](tour.html#thinking) · [Reproduce its results](custom-scenario.md)

## Your own activity

Open **Today → For you**. Choose **My priority** to steer one suggestion. Rehearsal remembers the selection in this folder. Changing it leaves simulation rankings alone.

- **What needs attention** looks first for overdue or at-risk commitments, then open decisions, other commitments and your last recorded choice.
- **Plan a follow-up** highlights an open decision. Automatic priority can choose this same step when it is the most relevant one. If a relevant message just arrived, check the new evidence on its card.
- **Keep my commitments** starts with what you owe. Unconfirmed suggestions stay in **Maybe**.
- **Learn from my choices** brings back your latest confirmed choice so you can check the outcome in Ledger.

**My connections** puts you at the center of the map. It shows up to eight matched contacts with the most messages. Select a person to inspect sent and received counts, then open their card. The map uses all visible messages. A busy thread does not imply a close relationship.

The four bars count messages marked as yours in the last four seven-day periods. Only decisions you explicitly recorded count as your choices. If more than half involved asking first or waiting, with at least two instances, the review suggests checking whether that helped. Timeouts, inferred actions, incoming messages and model output cannot establish your preferences. The view reflects the sources you shared. It never sends a reminder to another person.

## Try three examples

| Goal | Look here | What could change your mind? |
|---|---|---|
| Understand Maya’s request | In `./start map`, open Maya’s card. Choose **Plan a follow-up**, then **Check assumptions**. | One message asks for a section at a time. A comparable review with a different request would challenge a broader inference. Ask whether that format still works. |
| Keep an estimate current | Paste `Packing time: 25 minutes per crate` as a record in Sources. Open **Today → What changed → Packing time → Review estimate**. | The starting estimate is 20. Check the conditions, save 24 if appropriate, then import `Packing time: 39 minutes per crate`. The new value is outside the current range. Earlier runs keep their original inputs. |
| Test a review policy | Give an approved text file to the agent. Open **World → Methods** and choose the relevant point. | Check its passage. Edit the interpretation or mapping. On a card, choose **How this is modeled → Review with**. In Compare, tick it under **What your guides suggest here** only when it informed the choice you actually took. |

The person card’s **My goal** changes the local suggestion for this visit. **Change goal** in Compare starts a new run only when you press **Run with this goal**. It offers named outcomes every choice supports in a finished, open comparison with one ranking objective. A reply and an agreement are different outcomes.

## Four classes in the design

The [design](design.html) describes four classes in §02. The standard build registers [eight forms](../crates/forms/src/lib.rs). A separate gateway supports voice. The examples and research in the design extend beyond what ships today.

| Class | Current implementation | Where the limits are |
|---|---|---|
| Rule | [Arithmetic, schedules, stocks and flows](../crates/forms/src/rule.rs). For example, a project’s planned working days determine its due date. | Exact only for the stated inputs and implemented calendar. A custom dependency on the map needs a rule to change a date. |
| Assumed | [Stated ranges](../crates/forms/src/assumed.rs) and explicit inputs. [Default replies](../packs/people/behaviours/reply_assumed.yaml) start at 50% with a best delay of one hour and a range of 0.25–24 hours. | This is a starting parameter. It says nothing about a particular person’s measured reply rate. For a new numeric card, intake widens each end by 10% of the supplied width. **Review estimate** edits the resulting bounds directly. |
| Fitted | [Base rate, timing, regression and amount](../crates/forms/src/fitted.rs). [Refits](../crates/learn/src/refit.rs) and [selection](../crates/learn/src/ladder.rs) have separate tests. | Only base rates are refitted from recorded outcomes. Shipped fitted numbers come from invented fixtures. Other forms can run with supplied parameters. Check the scored count and the comparisons with baselines. |
| Voice | [A gateway form](../crates/forms/src/voice.rs), [fidelity tests](../crates/learn/tests/fidelity_gate.rs) and rehearsal with replayed responses. | The [optional local adapter](local-model.md) needs explicit record access, voice evaluation and a current pass for the specific person. Practice and evidence lookup work without it. |

## Which entities are covered?

| Entity | What the pack supplies | Important missing input |
|---|---|---|
| [Person](../packs/people/behaviours) | Reply assumptions, candidate timing and context models, records and user-correctable statements. | Comparable exchanges across threads. Working hours, load and weekend effects require suitable data and an active model. A guide cannot establish a personal characteristic. |
| [Team or meeting](../packs/people/behaviours/team_decides.yaml) | Stated-range decisions, and a stated-range reply to an ask put to a team. | A group decision rule and enough group outcomes to test it. A list of attendees alone says little about who decides. |
| [Project](../packs/work/behaviours) | Working-day schedules, delay timing and missed milestones. | Start, planned duration and actual completion. Some custom choices have no shared measurable outcome. |
| [Order](../packs/delivery/behaviours/lead_time.yaml) or [money](../packs/money/behaviours) | Lead-time assumptions, account rules and amount models. | Dated quotes and receipts or an appropriate statement. These operate only on the fields defined in the pack. |
| Site, environment or custom entity | A user-defined kind, observations, named links and numeric estimates with units. | Define an observable event, update rule, choices and settlement question for an executable scenario. See the [working Cedar Ridge example](custom-scenario.md) for a four-choice model of a new station type. |

**Review connections** edits an outgoing link on its starting card. [Custom links](../crates/intake/src/files.rs) retain their direction and strength. Effects require a compatible behavior that reads the link. A shared source indicates co-occurrence. In Compare, **Behind this comparison → Who else this touches** lists up to five confirmed links of the decision's subject. Each says whether a behavior in the run reads it. The list changes no result.

## How updates work

- **New evidence.** Today refreshes on local change events. **What changed** shows the latest matching source per entity and recent card revisions from the last seven days, up to 20 at a time. Source alerts check the latest 512 visible messages and documents in that window, using complete lines within the first 16,384 characters. Earlier records remain available in their sources. Measurements outside the range come first. Incoming mail from a known sender can draw attention to an open decision. A message alone cannot prove it resolves that decision.
- **Source matching.** For a named non-person card use a line such as `Cedar Mill: delivery moved to Friday`. A numeric proposal requires a unique card name and the complete measure, such as `Packing time: 25 minutes per crate`. Free-form interpretation goes through your agent. Check the original, especially when several lines conflict. Scores, simulations and method documents never feed this matcher.
- **Your corrections.** Edit a belief, add an observation, review an estimate or revise a connection. Saved estimates and links have before-and-after history. Acknowledging visible updates only clears those alerts. It does not make a proposal true. Check-ins, deadlines, corrected forecasts and the weekly review remain separate on Today.
- **Automatic learning.** [Calibration](../crates/learn/src/calibration.rs) fits a weekly correction for eligible yes/no questions after 50 or more scored forecasts on the tuning side. A candidate must improve Brier score on the next 20%. [Promotion](../crates/learn/src/ladder.rs) compares paired scored outcomes and can reverse if performance falls. History quality matters. A single edit never establishes reliability.
- **Scope.** These alerts are in the app. For connectors owned by Claude Code or Codex, [watch a local snapshot](connector-watch.md) that the agent refreshes on an approved schedule. An enabled native source can sync under its configured permissions. Stopping the reader in Sources leaves any separately scheduled export in the agent’s control.

## Bring a method through an agent

The [shared skill](../integrations/skills/rehearsal/SKILL.md) covers both agents. Ask it to extract up to seven ideas per section and 200 per guide from an approved UTF-8 file. A method comes whole, as one point: its steps, the words to use and what to avoid. Each point has its chapter and section when present, an exact passage from the visible text, a short interpretation and one of four mappings. Import an edited guide under the same name to keep accepted points whose passages still match and review the changes.

| Idea | Maps to | What acceptance does |
|---|---|---|
| Claim | Assumption | Records guidance to test separately from personal evidence. |
| Move | Choice | Links to an existing pack choice if selected. |
| Cue | Trigger | Matches an existing pack trigger if selected. |
| Measure | Outcome | Matches an existing resolvable question if selected. |

A point of any kind can also be tied to a person, a kind, a trigger or a question. Points left untied and unlinked remain notes. Compare, Rehearse, a person's next step and the Claude panel look up the points that apply and cite them by chapter and section. Where more than five apply, each gives the few that fit the words at hand and says why. A [table of phrases](../crates/intake/src/methods/fit.rs) in English and Chinese tells what a message does, such as asking for a date or saying no, and the headings of a guide tell what a method is for. A message in other words finds no method, and none is guessed. The Claude panel also gets the title of every chapter, and reads one whole when its title fits what is meant. Two points that go opposite ways, or a point that goes against what is known about a person, are shown together. The topics compared this way are a [short list of English phrases](../crates/intake/src/methods/stance.rs), and you can correct what a point speaks for. An article can suggest a model revision. A user must review the proposal before changing a range, link or pack rule. Guidance can receive helped or harmed counts when you explicitly record it with a compatible choice and a forecast settles. These counts describe the record and cannot establish causality.

The local fallback reads every section of a page up to 64 MB. It uses [extractive rules](../crates/intake/src/methods/extract.rs) for steps and sentence cues. It does not understand an arbitrary book. An agent can submit interpretations with matching source excerpts. The server [checks each passage](../crates/intake/src/methods/mod.rs) before storing the original and the drafts. A quote match verifies the words. You decide whether the interpretation holds.

[Live browser scenarios](../web/e2e/first.live.spec.ts) · [Incoming evidence](../web/e2e/discover.live.spec.ts) · [Method scoring](../crates/intake/tests/methods.rs) · [Goal changes](../crates/advisor/tests/situations.rs) · [Model tests](../crates/learn/tests)
