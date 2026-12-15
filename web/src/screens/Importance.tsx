// How importance works (#167): what the score counts, what each signal can add and what the
// score does not say. The server writes the words from the weights it ranks with.
import type { Graph } from "../view";

/**
 * How wide the mark of an entity with this score is, in pixels, from 36 to 72. Its area
 * grows evenly with the score, and nothing else changes it, so two marks can be compared.
 */
export const markSize = (score: number) => Math.round(Math.sqrt(36 ** 2 + (72 ** 2 - 36 ** 2) * (score / 100)));

export function Importance({ how }: { how: Graph["importance"] }) {
  return (
    <details className="km-importance">
      <summary>How importance works</summary>
      <p>{how.about}</p>
      <table>
        <thead>
          <tr>
            <th scope="col">What counts</th>
            <th scope="col">Adds up to</th>
            <th scope="col">Reached at</th>
          </tr>
        </thead>
        <tbody>
          {how.signals.map((s) => (
            <tr key={s.counts}>
              <th scope="row">{s.counts}</th>
              <td>{s.worth}</td>
              <td>{s.full}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <ul>
        {how.limits.map((l) => (
          <li key={l}>{l}</li>
        ))}
      </ul>
    </details>
  );
}
