import { useState } from "react";
import { StoryScene } from "./StoryScene";
import "../../styles/thinking.css";

// Fixed replay of the CLI test in crates/cli/tests/fieldsite.rs (seed 17).
// No demo data or choices are written into the new owner's folder.
const steps = [
  [
    "Goal",
    "Can the survey arrive on time?",
    "Cedar Ridge has six hours before its relay shuts down. Success means the whole survey arrives before then.",
  ],
  [
    "Assumption",
    "Start with an estimate",
    "An upload might take four hours. Signal quality varies, so Rehearsal tries both faster and slower transfers.",
  ],
  [
    "Simulation",
    "Try the same choice 40 times",
    "Uploading now beats the deadline in 24 of 40 simulations. A signal check takes an hour. We have no evidence that it speeds up the transfer.",
  ],
  [
    "Evidence",
    "One transfer took longer",
    "A field log reports seven hours. Was the signal unusually weak? Check the conditions before using this as the new estimate.",
  ],
  [
    "Feedback",
    "Change one assumption and replay",
    "At seven hours, only 14 of 40 uploads arrive on time. That’s 10 fewer than before. The first run stays available for comparison.",
  ],
];

function Runs({ count, label }: { count: number; label: string }) {
  return (
    <div className="example-runs">
      <div>
        <b>{label}</b>
        <span>{count} of 40 on time</span>
      </div>
      <div className="dots" aria-hidden="true">
        {Array.from({ length: 40 }, (_, i) => (
          <i key={i} data-hit={i < count} />
        ))}
      </div>
    </div>
  );
}

export function Thinking() {
  const [step, go] = useState(0);
  const last = step === steps.length - 1;
  const [stage, title, body] = steps[step];
  return (
    <section className="card thinking" aria-label="How Rehearsal thinks">
      <header>
        <h2>How Rehearsal thinks</h2>
        <span>Example · Cedar Ridge · No data saved</span>
      </header>
      <ol>
        {steps.map(([name], i) => (
          <li key={name} aria-current={i === step ? "step" : undefined} data-done={i < step}>
            {name}
          </li>
        ))}
      </ol>
      <div className="thinking-step" aria-live="polite">
        <div>
          <small>
            {step + 1} / {steps.length} · {stage}
          </small>
          <h3>{title}</h3>
          <p>{body}</p>
        </div>
        <div className="illustration">
          {step < 2 ? (
            <StoryScene field phase={step === 0 ? "idle" : "outbound"}
              title={step === 0 ? "6 h until shutdown" : "4 h estimated · 6 h available"} />
          ) : step === 3 ? (
            <div className="relay-log">
              <span>Relay log · Cedar Ridge</span>
              <strong>7 hours per upload</strong>
              <small>Earlier estimate · 4 hours</small>
            </div>
          ) : (
            <>
              <Runs count={24} label="4 hours" />
              {last && <Runs count={14} label="7 hours" />}
              <small>Each square is one simulated upload.</small>
            </>
          )}
        </div>
      </div>
      <div className="thinking-nav">
        <span>
          {last ? "Check the next real transfer against both estimates." : "Invented example · Your records stay separate."}
        </span>
        {step > 0 && (
          <button className="btn btn-s" onClick={() => go(step - 1)}>
            Back
          </button>
        )}
        <button className="btn" onClick={() => go(last ? 0 : step + 1)}>
          {last ? "Start over" : "Next · " + steps[step + 1][0]}
        </button>
      </div>
    </section>
  );
}
