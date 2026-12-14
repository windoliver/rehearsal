// Writes one JSON Schema per view model into web/schema/, from the types in src/view/.
// Run with `npm run schema`. test/schema.test.ts fails when a committed schema is stale.
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { createGenerator } from "ts-json-schema-generator";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

export const VIEWS = {
  shell: "ShellView",
  today: "TodayView",
  compare: "CompareView",
  runs: "RunsView",
  rehearse: "RehearseView",
  world: "WorldView",
  entity: "EntityView",
  map: "MapView",
  ledger: "LedgerView",
  sources: "SourcesView",
};

export function schemas() {
  const generator = createGenerator({
    path: join(root, "src/view/*.ts"),
    tsconfig: join(root, "scripts/schema.tsconfig.json"),
    type: "*",
    expose: "export",
    topRef: false,
    jsDoc: "extended",
    skipTypeCheck: true,
    additionalProperties: false,
  });
  const out = {};
  for (const [name, type] of Object.entries(VIEWS)) {
    const schema = generator.createSchema(type);
    schema.$id = `${name}.schema.json`;
    schema.title = `${type}: the view model of ${name === "shell" ? "the sidebar" : `the ${name} screen`}`;
    out[name] = JSON.stringify(schema, null, 2) + "\n";
  }
  return out;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  for (const [name, text] of Object.entries(schemas())) {
    writeFileSync(join(root, "schema", `${name}.schema.json`), text);
    console.log(`schema/${name}.schema.json`);
  }
}
