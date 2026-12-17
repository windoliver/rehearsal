import { useEffect, useId, useState } from "react";
import { Card } from "../../parts/Panel";

type Waiting = { waiting: true; words: string[]; kept_in: string } | { waiting: false };

/**
 * First run in one chat, sentence 5: the recovery phrase of a key made with no terminal to
 * show it on, as when an agent started the server. Today shows it until you say you wrote
 * it down. After that neither the page nor `rehearsal up` shows it again.
 */
export function RecoveryPhrase() {
  const [shown, setShown] = useState<Waiting>({ waiting: false });
  const [failed, setFailed] = useState(false);
  const heading = useId();
  useEffect(() => {
    let open = true;
    fetch("/privacy/phrase", { headers: { accept: "application/json" } })
      .then((r) => (r.ok ? (r.json() as Promise<Waiting>) : { waiting: false as const }))
      .then((v) => open && setShown(v))
      .catch(() => undefined);
    return () => {
      open = false;
    };
  }, []);
  if (!shown.waiting) return null;
  const written = async () => {
    const r = await fetch("/privacy/phrase/written", { method: "POST", headers: { "content-type": "application/json" }, body: "{}" });
    if (r.ok) setShown({ waiting: false });
    else setFailed(true);
  };
  return (
    <Card as="section" className="phrase" aria-labelledby={heading}>
      <h2 id={heading}>Your recovery phrase</h2>
      <p>
        Your data is encrypted, and its key is kept in {shown.kept_in}. If the key is ever lost, only these 24 words
        open your data again. Write them down and keep them away from this computer. They show here until you say you
        wrote them down, and then never again.
      </p>
      <ol className="phrase-words">
        {shown.words.map((word, i) => (
          <li key={i}>{word}</li>
        ))}
      </ol>
      <div className="actions">
        <button className="btn" type="button" onClick={() => void written()}>
          I wrote it down
        </button>
      </div>
      {failed && <p role="alert">That was not saved. Try again.</p>}
    </Card>
  );
}
