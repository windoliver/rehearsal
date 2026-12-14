// Each cell is three CSS pixels. Use the same grid and palette in both themes.
const sprites = {
  mail: [
    "       aaa   ", "      a   a  ", "  bbbbbbb a  ", "  b     b a  ",
    "  b bbb b a  ", "aaaaaaaaaaaaa", "a a       a a", "a  a     a  a",
    "a   a   a   a", "a  b aaa b  a", "a b       b a", "abbbbbbbbbbba", "aaaaaaaaaaaaa",
  ],
  map: [
    "     aaa     ", "    aaaaa    ", "     aaa     ", "    aaaaa    ",
    "   aaaaaaa   ", "      i      ", "  iiiiiiiii  ", "  i       i  ",
    " bbb     bbb ", "bbbbb   bbbbb", " bbb     bbb ", "bbbbb   bbbbb", "bbbbb   bbbbb",
  ],
  compare: [
    "         aaa ", "         aaa ", "     iiiiaaa ", "     i       ",
    "     i   bbb ", "iii  i   bbb ", "iiiiiiiiibbb ", "iii  i       ",
    "     i   aaa ", "     iiiiaaa ", "         aaa ", "             ", "iiiiiiiiiiiii",
  ],
  you: [
    "    bbbbb    ", "   bbbbbbb   ", "  bbbbbbbbb  ", "  bbb   bbb  ",
    "  b  i i  b  ", "  b       b  ", "   b  i  b   ", "    bbbbb    ",
    "     bbb     ", "   bb i bb   ", "  bbb i bbb  ", " bbbb i bbbb ", " bbbbbbbbbbb ",
  ],
  person: [
    "     aaa     ", "   aaaaaaa   ", "  aaaaaaaaa  ", "  aaa   aaa  ",
    "  a  i i  a  ", "  a       a  ", "   a  i  a   ", "    aaaaa    ",
    "    b   b    ", "  aa b b aa  ", " aaa  b  aaa ", " aaaa b aaaa ", " aaaaaaaaaaa ",
  ],
};

const paths = Object.fromEntries(Object.entries(sprites).map(([key, rows]) =>
  [key, ["a", "b", "i"].map(color => rows.map((row, y) =>
    [...row].map((cell, x) => cell === color ? `M${x} ${y}h1v1h-1z` : "").join("")).join(""))]));

export type Icon = keyof typeof sprites;

/** The icon of a kind, by its name, where there is one. */
export const kindIcon = (kind: string): Icon | undefined => kind === "person" ? kind : undefined;

export function Pixel({ icon }: { icon: Icon }) {
  return <svg className="pixel" width="39" height="39" viewBox="0 0 13 13" shapeRendering="crispEdges" aria-hidden="true">
    {paths[icon].map((d, i) => d && <path key={i} d={d} fill={["var(--accent)", "var(--s1)", "var(--ink)"][i]} />)}
  </svg>;
}
