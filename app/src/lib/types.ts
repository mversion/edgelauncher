// config.json as the Rust side reads and writes it (PascalCase keys, same as the WPF version).
// Unknown keys are kept on both sides, so objects are spread rather than rebuilt when edited.

export type Kind = 'App' | 'Url' | 'Hotkey' | 'HotkeySwitch' | 'Text' | 'Macro' | 'MacroToggle' | 'Media' | 'Zoom' | 'HomeAssistant';

export interface Placement { X: number; Y: number; Width: number; Height: number; Title?: string }

export interface Item {
  Id: string;
  Name: string;
  Kind: Kind | string;
  Target: string;
  Arguments?: string;
  WorkingDir?: string;
  Alternate?: string;
  RunAsAdmin: boolean;
  AppendEnter: boolean;
  KeyDelayMs: number;
  Icon?: string;
  HomeGroup?: string;
  SourceId?: string;
  Placement?: Placement;
  [k: string]: unknown;
}

export interface Group { Id: string; Name: string; Collapsed: boolean; Items: Item[]; [k: string]: unknown }

export interface HotSpot { Monitor: string; Corner: string }

export interface Settings {
  Columns: number;
  ShowLabels: boolean;
  Theme: string;
  Style: string;
  Acrylic: boolean;
  StartWithWindows?: boolean;
  CloseDelayMs: number;
  HotCorner: string;
  OpenOnTrayHover: boolean;
  HomeAssistantCredential?: string;
  HomeAssistantUrl?: string;
  HomeAssistantToken?: string;
  HotSpots?: HotSpot[];
  HotCornerDelayMs: number;
  [k: string]: unknown;
}

export interface Config { Settings: Settings; Groups: Group[]; [k: string]: unknown }

export interface Boot {
  version: string;
  dataFolder: string;
  isOverride: boolean;
  installed: boolean;
  styleOverride?: string | null;
  themeOverride?: string | null;
  problem?: string | null;
}

export interface SystemLook { dark: boolean; transparency: boolean; accentDark: string; accentLight: string }

export interface Monitor {
  id: string;
  label: string;
  bounds: { l: number; t: number; r: number; b: number };
  work: { l: number; t: number; r: number; b: number };
  primary: boolean;
  scale: number;
}

export const PINNED = 'pinned';
