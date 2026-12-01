import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { saveConfig, useConfig, type Config } from "../useConfig";

/**
 * Temporarily allow the current panel to receive keyboard focus for typing. Only the bar and notch
 * need this (the backend ignores other labels); the launcher already takes focus.
 */
const activate = (enable: boolean) =>
  invoke("panel_activation", { label: getCurrentWindow().label, enable }).catch(() => {});

type Info = { dir: string; count: number; error: string | null };
type MaskStatus = {
  total: number;
  masked: number;
  skipped: number;
  masks_dir: string;
  running: boolean;
};

export default function WallpaperSettings() {
  const cfg = useConfig();
  const [dir, setDir] = useState("");
  const [cmd, setCmd] = useState("");
  const [durMs, setDurMs] = useState(1800);
  const [info, setInfo] = useState<Info | null>(null);
  const [masks, setMasks] = useState<MaskStatus | null>(null);
  const [maskProgress, setMaskProgress] = useState<string | null>(null);

  const refreshMasks = useCallback(() => {
    invoke<MaskStatus>("wallpaper_mask_status")
      .then((m) => setMasks(m))
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (!cfg) return;
    setDir(cfg.wallpaper_dir);
    setCmd(cfg.wallpaper_command);
    setDurMs(cfg.wallpaper_transition_ms ?? 1800);
  }, [cfg]);

  // Check the folder: how many images were found.
  useEffect(() => {
    if (!cfg || cfg.wallpaper_switcher !== "builtin") return;
    let cancelled = false;
    invoke<{ dir: string; items: unknown[]; error: string | null }>("list_wallpapers", {
        thumbs: false,
      })
      .then((r) => {
        if (!cancelled) setInfo({ dir: r.dir, count: r.items.length, error: r.error });
      })
      .catch(() => {});
    refreshMasks();
    return () => {
      cancelled = true;
    };
  }, [cfg?.wallpaper_dir, cfg?.wallpaper_switcher, refreshMasks]);

  useEffect(() => {
    const u1 = listen<string>("wallpaper-masks-progress", (e) => {
      setMaskProgress(e.payload);
    });
    const u2 = listen<boolean>("wallpaper-masks-done", () => {
      refreshMasks();
    });
    return () => {
      u1.then((fn) => fn());
      u2.then((fn) => fn());
    };
  }, [refreshMasks]);

  if (!cfg) return null;

  const save = (patch: Partial<Config>) => saveConfig({ ...cfg, ...patch }).catch(() => {});
  const builtin = cfg.wallpaper_switcher === "builtin";

  return (
    <>
      <div className="srow">
        <div className="srow__label">Wallpaper switcher (launcher: &gt; then Wallpaper)</div>
        <div className="srow__ctl">
          <div className="segmented segmented--small">
            <button
              className={builtin ? "segmented__on" : ""}
              onClick={() => save({ wallpaper_switcher: "builtin" })}
            >
              Built-in
            </button>
            <button
              className={!builtin ? "segmented__on" : ""}
              onClick={() => save({ wallpaper_switcher: "external" })}
            >
              External command
            </button>
          </div>
        </div>
      </div>

      {builtin ? (
        <>
          <div className="srow">
            <div className="srow__label">Wallpaper folder (empty = Pictures)</div>
            <div className="srow__ctl">
              <input
                className="sinput"
                value={dir}
                placeholder="D:\Wallpapers"
                spellCheck={false}
                onChange={(e) => setDir(e.target.value)}
                onFocus={() => activate(true)}
                onBlur={() => {
                  activate(false);
                  if (dir.trim() !== cfg.wallpaper_dir) save({ wallpaper_dir: dir.trim() });
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter") e.currentTarget.blur();
                }}
              />
            </div>
            {info && (
              <div className={`hotkeynote ${info.error ? "settings__warn" : ""}`}>
                {info.error ?? `${info.count} images in ${info.dir}`}
              </div>
            )}
          </div>

          <div className="srow">
            <div className="srow__label">Transition animation</div>
            <div className="srow__ctl">
              <div className="segmented segmented--small">
                <button
                  type="button"
                  className={(cfg.wallpaper_transition ?? true) ? "segmented__on" : ""}
                  onClick={() => save({ wallpaper_transition: true })}
                >
                  On
                </button>
                <button
                  type="button"
                  className={!(cfg.wallpaper_transition ?? true) ? "segmented__on" : ""}
                  onClick={() => save({ wallpaper_transition: false })}
                >
                  Off
                </button>
              </div>
            </div>
          </div>

          {(cfg.wallpaper_transition ?? true) && (
            <>
              <div className="srow">
                <div className="srow__label">Transition style</div>
                <div className="srow__ctl">
                  <div className="segmented segmented--small">
                    {(["auto", "contagion", "outline"] as const).map((m) => (
                      <button
                        key={m}
                        type="button"
                        className={(cfg.wallpaper_transition_mode ?? "auto") === m ? "segmented__on" : ""}
                        onClick={() => save({ wallpaper_transition_mode: m })}
                      >
                        {m === "auto" ? "Auto" : m === "contagion" ? "Contagion" : "Outline"}
                      </button>
                    ))}
                  </div>
                </div>
              </div>

              {(cfg.wallpaper_transition_mode ?? "auto") !== "contagion" && (
                <div className="srow">
                  <div className="srow__label">Outline masks (AI subject cutout)</div>
                  <div className="srow__ctl">
                    <button
                      type="button"
                      className="wmset__btn"
                      disabled={masks?.running}
                      onClick={() => {
                        setMaskProgress("Starting Outline mask generator…");
                        invoke("generate_wallpaper_masks", { force: false })
                          .then(() => refreshMasks())
                          .catch((e) => setMaskProgress(String(e)));
                      }}
                    >
                      {masks?.running ? "Generating…" : "Generate masks"}
                    </button>
                  </div>
                  <div className="hotkeynote">
                    {maskProgress ??
                      (masks
                        ? `${masks.masked} / ${masks.total} outline masks ready` +
                          (masks.skipped > 0 ? ` · ${masks.skipped} contagion` : "") +
                          " (first run downloads rembg AI model)"
                        : "Auto uses Outline when a mask exists, otherwise Contagion")}
                  </div>
                </div>
              )}

              <div className="srow">
                <div className="srow__label">Transition duration ({(durMs / 1000).toFixed(1)}s)</div>
                <div className="srow__ctl">
                  <input
                    type="range"
                    min={400}
                    max={4000}
                    step={100}
                    value={durMs}
                    onChange={(e) => setDurMs(Number(e.target.value))}
                    onPointerUp={() => save({ wallpaper_transition_ms: durMs })}
                    onKeyUp={() => save({ wallpaper_transition_ms: durMs })}
                  />
                </div>
              </div>
            </>
          )}
        </>
      ) : (
        <div className="srow">
          <div className="srow__label">Command to run</div>
          <div className="srow__ctl">
            <input
              className="sinput"
              value={cmd}
              placeholder='e.g. "C:\Tools\wallswitch.exe"'
              spellCheck={false}
              onChange={(e) => setCmd(e.target.value)}
              onFocus={() => activate(true)}
              onBlur={() => {
                activate(false);
                if (cmd.trim() !== cfg.wallpaper_command) save({ wallpaper_command: cmd.trim() });
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
              }}
            />
          </div>
        </div>
      )}
    </>
  );
}
