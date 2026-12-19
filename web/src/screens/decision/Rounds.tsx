// Compare · a few rounds, from `/view/compare/{situation}/rounds`. Round 1 is your move,
// round 2 is what came back by the next round, and round 3 is each next move played from
// there on the same runs. Information only: it changes no share above and no
// recommendation, and gives no one a payoff.
import { day } from "../../time";
import { key, pathSummary, percent, pretty, sentence, Section, useRemote } from "./shared";

type NextMove = { choice: string; runs: number; failed: number; reached: number };
type Response = { step: string | null; runs: number; share: number; wait: number; next: NextMove[] };
type Move = { choice: string; next_at: string; runs: number; responses: Response[]; other: number };
type Player = { entity: string; did: { event: string; runs: number }[] };
type RoundsView = {
  rounds?: {
    lead: { question: string; outcome: string };
    players: Player[];
    moves: Move[];
    unplayed?: string | null;
  };
  waiting?: string;
  withheld?: string;
};

const waiting = (v: RoundsView) => !!v.waiting;

/** "4 of 24 runs", with the share kept whole. */
const of = (share: number, runs: number) => (
  <span className="oh">
    {Math.round(share * runs)} of {runs} runs
  </span>
);

export function Rounds({
  id,
  name,
  names = {},
  questionText = {},
}: {
  id: string;
  name: (choice: string) => string;
  names?: Record<string, string>;
  questionText?: Record<string, string>;
}) {
  const { data: v } = useRemote<RoundsView>("/view/compare/" + key(id) + "/rounds", true, waiting);
  if (!v) return null;
  const r = v.rounds;
  const person = (entity: string) => (Object.hasOwn(names, entity) ? names[entity] : sentence(entity));
  const total = r?.moves.reduce((n, m) => n + m.runs, 0) ?? 0;
  const goal = r ? sentence(questionText[r.lead.question] ?? r.lead.question) + " · " + sentence(r.lead.outcome) : "";
  return (
    <Section id="compare.rounds" title="A few rounds" note="From the runs above · information only">
      <p>
        Round 1 is your move. Round 2 is what came back by the next round, halfway to the goal’s date. Round 3 plays
        each next move from there, on the same runs. No one is given a payoff: each person does what their model does.
        It changes no share above and no recommendation.
      </p>
      {v.withheld && <p className="caveat">{v.withheld}</p>}
      {v.waiting && <p>{sentence(v.waiting)}</p>}
      {r && (
        <>
          <p>
            <b>Goal</b> · {goal}
          </p>
          <p>
            <b>Who is involved</b>
          </p>
          <ul className="rounds-who">
            {r.players.map((p) => (
              <li key={p.entity}>
                {person(p.entity)} ·{" "}
                {p.did.length
                  ? p.did.map((d) => pretty(d.event) + " in " + d.runs + " of " + total + " runs").join(" · ")
                  : "did nothing in any run"}
              </li>
            ))}
          </ul>
          {r.unplayed && <p className="caveat">{r.unplayed}</p>}
          <ul className="learn rounds">
            {r.moves.map((m) => (
              <li key={m.choice} data-move={m.choice}>
                <b>{sentence(name(m.choice))}</b>
                <span>By {day(m.next_at)}:</span>
                <ul>
                  {m.responses.map((x) => {
                    const best = Math.max(x.wait, ...x.next.map((n) => n.reached));
                    const lead = x.next.length > 0 && [x.wait, ...x.next.map((n) => n.reached)].filter((s) => s === best).length === 1;
                    const tag = (share: number) => lead && share === best && <span className="tag">Most runs reach the goal</span>;
                    return (
                      <li key={x.step ?? "nothing"} data-response={x.step ?? "nothing"}>
                        {x.step ? pathSummary(x.step, names) : "Nothing back yet"} · {of(x.share, m.runs)}
                        {x.next.length === 0 ? (
                          <span> · {percent(x.wait)}% reach the goal</span>
                        ) : (
                          <ul>
                            <li data-next="wait">
                              Wait · {percent(x.wait)}% reach the goal {tag(x.wait)}
                            </li>
                            {x.next.map((n) => (
                              <li key={n.choice} data-next={n.choice}>
                                {sentence(name(n.choice))} on {day(m.next_at)} · {percent(n.reached)}% reach the goal
                                {n.failed > 0 && " · " + n.failed + " runs failed"} {tag(n.reached)}
                              </li>
                            ))}
                          </ul>
                        )}
                      </li>
                    );
                  })}
                  {m.other > 0 && <li>Something else · {m.other} runs</li>}
                </ul>
              </li>
            ))}
          </ul>
          <p className="src">Each figure is a share of these runs as played, not a chance, and is not adjusted toward your record.</p>
        </>
      )}
    </Section>
  );
}
