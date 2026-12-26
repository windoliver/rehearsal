# Optional local model

The quickstart, evidence lookup, agent-assisted intake, decision comparisons and all demo launchers work without this setting. This adapter is for a model **you already run locally**. It never installs a model, launches an agent or borrows a connector login.

## Set it up in Sources

Start your local model app and its server first, for example Ollama or LM Studio, with a model loaded. Then open **Sources → Local model** and choose **Find a model**. It checks the usual ports of Ollama (11434), LM Studio (1234) and llama.cpp (8080), and any port you enter under **Another port**. Finding a server only reads its list of models. Pick a model, choose the opt-ins below, and choose **Use this model**. The app writes `local-model.json` for you, under the same rules as a file written by hand. **Turn off** removes it.

With no model, or one that may not read your records, Rehearse is timing practice only. It says so once and links to this panel.

## Choose what the model can see

To write the file by hand instead, create `local-model.json` in the data folder printed by `./start`. Use the name and port of your own local chat completions server. A minimal example is

```json
{
  "model": "my-local-model",
  "port": 8080
}
```

This enables title or topic recall in **World → Methods → Add a method**. Choose a recalled source and leave its text blank. Check the result against the original. The app labels unverified recollections. Supplying a text directly still uses local passage extraction or the reviewed agent handoff.

| Setting | Default | What enabling it authorizes |
|---|---|---|
| `allow_records` | false | Local extraction and naming from records in this folder, including work records, and first drafts of a reply in Rehearse, which also read how you write from messages you sent. World uses cached names. Every 30 minutes a job also drafts the projects, teams and other things that new records name, up to ten a run, and stops while 30 drafts wait in World. The scheduled memory job tries up to four new names per pass and stops on failure. Use only with a service approved for this data. |
| `evaluate_voice` | false | The scheduled fidelity check and eligible rehearsal replies. Requires `allow_records`. Model evaluation can involve thousands of calls. |

An invalid configuration leaves record processing and voice evaluation offline. Correct the file before asking for title recall.

The adapter connects to `http://127.0.0.1:<port>/v1/chat/completions`. The client disables redirects and environment proxies for local calls. Verify the service itself keeps requests on your machine. Each request carries the JSON schema of the reply as `response_format`, which Ollama, LM Studio and llama.cpp use to hold the model to it. Another server must accept or ignore that field. The app still checks every reply and drops one that does not fit, and small models can fail more often. No model key belongs in this file. Removing it disables the adapter on subsequent requests. Stop the server first if work may already be running.

## What the check measures

The [local adapter](../crates/server/src/local_model/) counts direct, one-to-one outgoing messages with a matching reply on the same source and thread within two days. It ignores unanswered messages and group threads. The check measures stance **conditional on a matched reply**. It cannot infer silence from an incomplete export. A historical bulk import may lack a card that was available before the evaluation window.

1. The scheduled check sees message headers before it claims a read. It requires at least 300 eligible replies for the person and a usable earlier card.
2. Only after a claim does the judge use the [stance rubric](../packs/people/rubrics/stance.yaml) on the corresponding replies. The predictor sees the earlier card and the outgoing message. The local judge uses the same model, so its labels are a proxy for human ratings. Hour and weekday use UTC. Unobserved inbox load is held at zero.
3. The [fidelity gate](../crates/learn/src/fidelity/) checks held-out performance, uncertainty, spread and card swaps. A setup change requires a fresh pass. Check **Measures and change history → Fidelity**. Practice and lookup remain available while the gate is closed.

Use a new model identifier when changing weights behind a local server. The app cannot detect changed weights behind an unchanged identifier. A pass applies only to the tested setup and person. It does not validate the size of a simulated effect or a prediction of anyone’s intentions.

## Verify without an account

Run `cargo test --locked -p cli --test local_model`. A loopback replay verifies the app’s real HTTP path, draft status and opt-in boundaries. The second test ingests invented mail and checks that the group message is excluded and the gate stays closed. The [live decision tests](../web/e2e/decision.live.spec.ts) use stored responses to exercise a pass, a failure and a rollback. They do not benchmark a new language model.
