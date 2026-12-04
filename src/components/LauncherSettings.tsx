import { useEffect, useState } from "react";
import { usePanelEdge } from "../theme";
import AppSettings, { ColorSettings } from "./Settings";
import PanelSettings from "./PanelSettings";
import WmSettings from "./WmSettings";

type Section = "app" | "panels" | "color" | "wm";

const SECTIONS: [Section, string][] = [
  ["app", "General"],
  ["panels", "Panels"],
  ["color", "Colors"],
  ["wm", "Window Manager"],
];

/** ORUMI's own settings, shown inside the launcher (`>setting`). Esc goes back to the list. */
export default function LauncherSettings({
  onBack,
  onWidth,
}: {
  onBack: () => void;
  onWidth?: (w: number | null) => void;
}) {
  const [section, setSection] = useState<Section>("app");
  const isTop = usePanelEdge() === "top";

  useEffect(() => {
    onWidth?.(
      section === "color" ? 720 : section === "wm" ? 860 : section === "panels" ? 840 : 780,
    );
  }, [section, onWidth]);
  useEffect(() => () => onWidth?.(null), [onWidth]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      const el = document.activeElement as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA")) {
        el.blur(); // first Esc leaves the field, the next one goes back
        return;
      }
      onBack();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onBack]);

  const tabs = (
    <div className="segmented">
      {SECTIONS.map(([id, label]) => (
        <button
          key={id}
          className={section === id ? "segmented__on" : ""}
          onClick={() => setSection(id)}
        >
          {label}
        </button>
      ))}
    </div>
  );

  const body = (
    <div className="lsettings__body">
      {section === "app" && <AppSettings />}
      {section === "panels" && <PanelSettings />}
      {section === "color" && <ColorSettings />}
      {section === "wm" && <WmSettings />}
    </div>
  );

  return (
    <div className="lsettings">
      {isTop ? (
        <>
          {tabs}
          {body}
        </>
      ) : (
        <>
          {body}
          {tabs}
        </>
      )}
      <div className="lsettings__hint">Esc to go back</div>
    </div>
  );
}

