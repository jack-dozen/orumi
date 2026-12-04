import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";

/**
 * True while the panel with this label is being shown by Rust.
 * Opening waits for a macrotask + two animation frames (with a forced layout flush in between)
 * so WebView2 waking from `SW_HIDE` always commits the off-screen initial layout before starting
 * the CSS slide transition.
 */
export function useEdgeVisible(label: string): boolean {
  const [shown, setShown] = useState(false);
  const timer = useRef(0);
  const raf1 = useRef(0);
  const raf2 = useRef(0);

  useEffect(() => {
    const clearPending = () => {
      window.clearTimeout(timer.current);
      cancelAnimationFrame(raf1.current);
      cancelAnimationFrame(raf2.current);
      timer.current = 0;
      raf1.current = 0;
      raf2.current = 0;
    };

    const unlisten = listen<boolean>(`edge-visible:${label}`, (e) => {
      clearPending();
      if (!e.payload) {
        setShown(false);
        return;
      }
      timer.current = window.setTimeout(() => {
        timer.current = 0;
        raf1.current = requestAnimationFrame(() => {
          void document.body.offsetHeight;
          raf2.current = requestAnimationFrame(() => {
            setShown(true);
          });
        });
      }, 0);
    });

    return () => {
      clearPending();
      unlisten.then((fn) => fn());
    };
  }, [label]);

  return shown;
}
