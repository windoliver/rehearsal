# Can we move the review?

[All demos](README.md) · [Try chat](../../../integrations/README.md#practise-a-conversation) · [Download MP4 · 28s](chat.mp4?raw=1)

**Try it** · `./start replay chat` · Guided replay with invented data. This guided replay uses stored replies. A personal folder requires a model that passes the reliability check. Without it, you can still write a draft and check past messages.

Ask Ann for two more weeks. When the first simulated reply keeps Friday on the table, try Monday. Watch how the next turn uses that exchange.

[![Two pixel characters take turns by the river. An envelope marks the first simulated reply, then 20 lights show the range of responses.](chat.webp)](chat.mp4?raw=1)

The character in headphones represents you. The character with the yellow scarf represents the model. In draft-only practice, you’ll see just your character.

Each light above the river represents one sample. Its color matches a bar in **Possible replies**. The first draft gets five conditional yeses and five agreements. When you ask about Monday, the first sample needs Friday’s deadline to change. Across all 20 replies, six lean yes and four agree.

This [browser test](../../../web/e2e/decision.live.spec.ts) uses invented history and stored model responses. It pauses the second sample so you can see the first. Playback is slowed for reading. Nothing is sent.

<details>
<summary>Read the transcript</summary>

- `0:00` **Can we move the review?** · Practise two private turns with Ann.
- `0:03` **Draft** · Ask Ann for two more weeks. The character in headphones is you.
- `0:07` **First reply** · One simulated reply accepts the delay if the review stays on Friday.
- `0:11` **Follow-up** · Try Monday while the other samples finish. Nothing is sent.
- `0:15` **20 samples** · The first draft gets 4 refusals, 5 doubts, 1 neutral reply, 5 leaning yes and 5 yeses.
- `0:19` **Same chat** · Sample 1 needs Friday to move. In this turn, 10 of 20 lean yes or agree to Monday.
- `0:23` **Monday depends on Friday.** · 3 — Refuse · 6 — Doubt or block · 1 — Neutral · 6 — Lean yes · 4 — Agree. Monday · 10 of 20 lean yes or agree. The other 10 range from a question to a refusal.

</details>

**Up next** · [Choose your priority and inspect your own activity](personal.md)
