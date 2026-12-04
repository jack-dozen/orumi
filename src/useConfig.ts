import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Hotkeys = { bar: string; notch: string; launcher: string };

export type PanelEdge = "left" | "right" | "top" | "bottom";

export type WmUiMode = "orumi" | "wm" | "off";

export type PanelPref = {
  enabled: boolean;
  edge: PanelEdge;
  hotedge: boolean;
};

export type PanelsConfig = {
  bar: PanelPref;
  notch: PanelPref;
  launcher: PanelPref;
  overlay: PanelPref;
  overview: boolean;
  switcher: boolean;
  activities: boolean;
};

/** mode "auto" = from the wallpaper; "windows" = follow Windows theme/accent; "custom" = uses `value`. */
export type ColorSlot = { mode: "auto" | "windows" | "custom"; value: string };

export type Colors = {
  bg0: ColorSlot; // panel background
  bg1: ColorSlot; // card background
  fg: ColorSlot; // text and icons
  accent: ColorSlot;
};

export type Config = {
  ui_scale: number;
  weather_city: string;
  bg_tint: number;
  colors: Colors;
  wallpaper_dir: string;
  wallpaper_switcher: "builtin" | "external";
  wallpaper_command: string;
  wallpaper_transition: boolean;
  wallpaper_transition_mode: "auto" | "contagion" | "outline";
  wallpaper_transition_ms: number;
  last_wallpaper?: string;
  alt_tab: boolean;
  touchpad_gestures: boolean;
  touchpad_swipe_up: "activities" | "overview";
  taskbar_autohide: boolean;
  taskbar_hidden: boolean;
  bar_app_style: "icons" | "dots";
  ui_style: "material" | "fluent";
  mica: boolean;
  screen_border: boolean;
  screen_border_size: number;
  search_placeholder: string;
  windows_theme_mode: "manual" | "auto";
  autostart: boolean;
  startup_animation: boolean;
  notifications_enabled: boolean;
  notifications_popup: boolean;
  notifications_suppress_native: boolean;
  win_key_action: "activities" | "launcher";
  wm_overview_ui: WmUiMode;
  wm_cheatsheet_ui: WmUiMode;
  wm_osd_ui: WmUiMode;
  panels: PanelsConfig;
  hotkeys: Hotkeys;
};

export type SaveResult = { config: Config; warnings: string[] };

/** Current config; updates when any window saves it. */
export function useConfig(): Config | null {
  const [config, setConfig] = useState<Config | null>(null);

  useEffect(() => {
    let cancelled = false;
    invoke<Config>("get_config")
      .then((c) => {
        if (!cancelled) setConfig(c);
      })
      .catch(() => {});
    const unlisten = listen<Config>("config-changed", (e) => setConfig(e.payload));
    return () => {
      cancelled = true;
      unlisten.then((fn) => fn());
    };
  }, []);

  return config;
}

export function saveConfig(config: Config): Promise<SaveResult> {
  return invoke<SaveResult>("set_config", { config });
}
