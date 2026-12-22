import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, type FocusEvent, type MouseEvent, type ReactNode } from "react";

type At = { text: string; x: number; y: number };
const TipContext = createContext<(at: At | null) => void>(() => {});

/** The one tooltip. Shown on hover and on keyboard focus, never only on hover. */
export function TipProvider({ children }: { children: ReactNode }) {
  const [at, setAt] = useState<At | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !at) return;
    const r = el.getBoundingClientRect();
    const x = Math.max(8, Math.min(window.innerWidth - r.width - 8, at.x + 12));
    let y = at.y - r.height - 10;
    if (y < 8) y = at.y + 18;
    el.style.left = `${x}px`;
    el.style.top = `${y}px`;
  }, [at]);
  return (
    <TipContext.Provider value={setAt}>
      {children}
      <div ref={ref} id="tip" className="tip" role="tooltip" hidden={!at}>
        {at?.text}
      </div>
    </TipContext.Provider>
  );
}

/** Handlers that show `text` beside an element on hover and on focus. */
export function useTip(text: string) {
  const set = useContext(TipContext);
  const shown = useRef(false);
  const show = useCallback(
    (e: MouseEvent | FocusEvent) => {
      const r = (e.currentTarget as Element).getBoundingClientRect();
      const m = e as MouseEvent;
      shown.current = true;
      set({ text, x: m.clientX || r.left + r.width / 2, y: m.clientY || r.top });
    },
    [set, text],
  );
  const hide = useCallback(() => {
    shown.current = false;
    set(null);
  }, [set]);
  // An element that goes with its screen gets no mouseleave: its text stayed over the next one.
  useEffect(() => () => {
    if (shown.current) set(null);
  }, [set]);
  return { onMouseEnter: show, onMouseMove: show, onMouseLeave: hide, onFocus: show, onBlur: hide, "aria-describedby": "tip" };
}

export function useTipSetter() {
  return useContext(TipContext);
}
