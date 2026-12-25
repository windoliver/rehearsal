import { useId, useState } from "react";
import { agentServed, askAgent } from "../app/Agent";

// Keep local paths, account details and record text out of external URLs.
const requests = {
  demo:
    "Open the Rehearsal demo with invented data in a separate folder. Show me one choice, what might change it, and how to check the result. Do not use personal records.",
  conversation:
    "Help me check a reply assumption in Rehearsal. Read what the decision is missing first. Use one comparable conversation from Gmail, Outlook or Slack, or a transcript. Check my personal folder first and keep demos separate. Show the account, dates and scope. Ask before reading or importing anything. Compare the request, reply and elapsed time with what we assumed. Leave changes for review. Never send a message.",
  measurement:
    "Help me verify an estimate in Rehearsal. Read what the decision is missing first. Use one measurement with its date, units and conditions. Check my personal folder and ask before reading a log or importing anything. Compare the actual value with the saved range. Show what might change and leave any correction for review.",
  evidence:
    "Help me test one hypothesis in Rehearsal. Read what the decision is missing first. Find a dated source that could change the conclusion. Use only approved public sources, an excerpt or one selected record. Check the folder and scope before reading. Show the alternative explanation, citation and remaining uncertainty. Ask before importing anything.",
  method:
    "Help me review a guide in Rehearsal. Check my goal and the file I approve. Extract up to seven useful ideas per section, 200 total. Keep each method whole: its steps, the words to use and what to avoid. Include each chapter and section heading and the exact visible passage. Map ideas to assumptions, possible choices, triggers or measurable outcomes. Measures need a count or resolution rule. Skip quiz questions. Show what is missing and leave proposals for me to review. Never infer personal traits from a guide.",
  intake:
    "Help me set up Rehearsal. Ask before reading or importing anything. First say which mail, chat and calendar connectors you have and which are missing, such as Gmail, Outlook, Slack or WhatsApp, and which code, document, ticket or company search tools you can read. Ask which to set up, and use a connected tool that covers a missing one. For each, ask which people or channels, up to five, and use the last 30 days. If this chat contains relevant user messages, preview just my words too. Draft the people, projects and links you find, each with its source, for me to confirm. Then suggest my first decision to compare, show the assumptions and run after I confirm. Offer to rehearse it. Never send a message.",
  monitor:
    "Keep one conversation current in Rehearsal. Show me the account, approved scope, export location, refresh schedule and stop date. Wait for my approval before reading or scheduling anything. Use the checkout’s connector-watch guide and a private local snapshot. Check scope on every refresh, report important changes and stop if access changes. Never send a message.",
  import:
    "Help me import a conversation into Rehearsal. Offer this chat first, then a selected local session, file or existing connector. Preview only my own words from an agent chat. Ask before reading a saved session or connector and before importing. Limit connected messages to one conversation from the last 7 days. Draft people, projects and links with evidence in World.",
};

export function AgentRequest({ task, provider }: { task: keyof typeof requests; provider?: "Gmail" | "Slack" | "Outlook" }) {
  const requestId = useId();
  const prompt = task === "import" && provider
    ? `Help me connect ${provider} to Rehearsal. Use my existing connector if available. Ask which people or channels, up to five, and use the last 30 days. Check the account and that scope with me before reading or importing. Draft the people, projects and links you find, each with its source, for me to confirm. Suggest a decision to compare only after that.`
    : requests[task];
  const encoded = encodeURIComponent(prompt);
  // First run in one chat: lead with the line to paste into the chat already open. For
  // setup that is the start command. A new chat below is the fallback, and it
  // carries the whole request, so it works without the plugin too.
  const start = task === "intake";
  // Served with the Claude panel, the request runs here first: the panel's session gets
  // the whole request. Pasting into another chat stays as the fallback.
  const here = agentServed();
  const [failed, fail] = useState("");
  return (
    <div className="agent-request">
      {here && (
        <div className="agent-here">
          <button
            type="button"
            className="btn"
            onClick={(e) => {
              e.currentTarget.closest("dialog")?.close();
              fail("");
              askAgent(prompt).catch((why: Error) => fail(why.message));
            }}
          >
            Ask Claude here
          </button>
          <span>Runs this request in the Claude panel, on this computer.</span>
          {failed && <p role="alert">{failed}</p>}
        </div>
      )}
      <label htmlFor={requestId}>Paste this in the chat you already have open</label>
      {start ? (
        <input id={requestId} readOnly onFocus={(event) => event.currentTarget.select()} value="/rehearsal:start" />
      ) : (
        <textarea id={requestId} readOnly rows={4} onFocus={(event) => event.currentTarget.select()} value={prompt} />
      )}
      <p>
        {start ? (
          <>
            In Codex, type <code>$rehearsal-start</code>. No chat open, or no Rehearsal plugin? Open a new chat below:
            it starts with the whole request.
          </>
        ) : (
          "No chat open? Open a new one below, and check that it opened in the Rehearsal folder before you send it."
        )}
      </p>
      <div className="actions">
        <a className="btn" rel="noreferrer" href={`claude-cli://open?repo=windoliver/rehearsal&q=${encoded}`}>
          Open in Claude Code
        </a>
        <a
          className="btn"
          rel="noreferrer"
          href={`codex://new?originUrl=https%3A%2F%2Fgithub.com%2Fwindoliver%2Frehearsal.git&prompt=${encoded}`}
        >
          Open in Codex
        </a>
      </div>
    </div>
  );
}
