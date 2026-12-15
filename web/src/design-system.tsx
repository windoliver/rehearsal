// Development-only Vite entry point. The live server embeds only the app.
import { createRoot } from "react-dom/client";
import { useState } from "react";
import "./styles";
import "./styles/design-system.css";
import { GroundingBadge } from "./parts/Badge";
import { Section } from "./screens/decision/shared";
import { Thinking } from "./screens/decision/Thinking";
import { StoryScene } from "./screens/decision/StoryScene";

const roles = [
  ["gold", "Action", "The next step"],
  ["observed", "Observed", "A dated record"],
  ["assumption", "Assumed", "A rule to check"],
  ["mint", "Simulated", "A possible outcome"],
] as const;

function Catalogue() {
  const [day, setDay] = useState(false);
  const [reply, setReply] = useState(false);
  return (
    <div className="app catalogue">
      <main className="screen">
        <div className="head">
          <div>
            <h1>The Last Ark</h1>
            <p>Rehearsal design system · Local examples</p>
          </div>
          <div className="actions">
            <button
              className="btn btn-p"
              onClick={() => {
                document.documentElement.dataset.theme = day ? "dark" : "light";
                setDay(!day);
              }}
            >
              {day ? "Ark night" : "Daylight"}
            </button>
          </div>
        </div>
        <Section id="system.roles" title="Meaning" note="Pair each colour with words">
          <div className="swatches">
            {roles.map(([token, label, use]) => (
              <div key={token} style={{ color: "var(--" + token + ")" }}>
                <b>{label}</b> <code>--{token}</code>
                <p>{use}</p>
              </div>
            ))}
          </div>
        </Section>
        <Thinking />
        <div className="cols">
          <Section id="system.context" title="Evidence and assumptions">
            <h2>What do we know?</h2>
            <p>
              <GroundingBadge grounding="observed" /> The log records one seven-hour upload.
            </p>
            <p>
              <GroundingBadge grounding="assumed" /> The next transfer will face similar conditions.
            </p>
            <p>
              <GroundingBadge grounding="rule" /> Only deliveries before the relay closes count.
            </p>
            <p>Keep the original log. Ask what might explain the delay before revising an estimate.</p>
          </Section>
          <Section id="system.turn" title="Private practice" note="Illustration only">
            <StoryScene phase={reply ? "reply" : "outbound"} title={reply ? "Possible reply" : "Draft message"} />
            <button className="btn" onClick={() => setReply(!reply)}>
              {reply ? "Show draft" : "Show possible reply"}
            </button>
          </Section>
        </div>
      </main>
    </div>
  );
}

document.documentElement.dataset.theme = "dark";
createRoot(document.getElementById("root")!).render(<Catalogue />);
