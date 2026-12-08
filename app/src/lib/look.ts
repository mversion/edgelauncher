// Colour themes and design styles, ported from the WPF version's Themes.cs and ApplyTheme.
// A theme is the glass tint, light or dark text, and the accent; a style is shape and motion.
import type { Item, Settings, SystemLook } from './types';

export interface Theme { name: string; dark: boolean | null; tint: string | null; tintAlpha: number; accent: string | null }
export interface Style { name: string; round: boolean; tileRadius: number; glyphRadius: number; tintScale: number; font: string }

export const THEMES: Theme[] = [
  { name: 'System', dark: null, tint: null, tintAlpha: 0, accent: null },
  { name: 'Light', dark: false, tint: null, tintAlpha: 0, accent: null },
  { name: 'Dark', dark: true, tint: null, tintAlpha: 0, accent: null },
  { name: 'Midnight', dark: true, tint: '#0E1A30', tintAlpha: 0xc8, accent: '#4CC2FF' },
  { name: 'Graphite', dark: true, tint: '#1C1C1C', tintAlpha: 0xdc, accent: '#F5A524' },
  { name: 'Forest', dark: true, tint: '#0D2417', tintAlpha: 0xc8, accent: '#4ADE80' },
  { name: 'Plum', dark: true, tint: '#26142A', tintAlpha: 0xc8, accent: '#F472B6' },
  { name: 'Nord', dark: true, tint: '#2E3440', tintAlpha: 0xd0, accent: '#88C0D0' },
  { name: 'Ink', dark: true, tint: '#000000', tintAlpha: 0xe8, accent: '#FF3B30' },
  { name: 'Paper', dark: false, tint: '#F3ECE2', tintAlpha: 0xd8, accent: '#C2410C' },
  { name: 'Mint', dark: false, tint: '#E6F4EC', tintAlpha: 0xd0, accent: '#047857' },
];

export const STYLES: Style[] = [
  { name: 'Fluent', round: true, tileRadius: 6, glyphRadius: 7, tintScale: 1.0, font: '"Segoe UI Variable Text", "Segoe UI", sans-serif' },
  { name: 'Glass', round: true, tileRadius: 14, glyphRadius: 10, tintScale: 0.55, font: '"Segoe UI Variable Text", "Segoe UI", sans-serif' },
  { name: 'Material', round: true, tileRadius: 16, glyphRadius: 16, tintScale: 1.25, font: '"Segoe UI Variable Display", "Segoe UI", sans-serif' },
  { name: 'Mono', round: false, tileRadius: 0, glyphRadius: 0, tintScale: 1.25, font: '"Cascadia Mono", Consolas, "Courier New", monospace' },
];

export const findTheme = (n: string) => THEMES.find((t) => t.name === n) ?? THEMES[0];
export const findStyle = (n: string) => STYLES.find((s) => s.name === n) ?? STYLES[0];

const hex = (h: string) => [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16)];
const rgba = (rgb: number[], a: number) => `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${+(a / 255).toFixed(3)})`;

export interface Look {
  style: Style;
  theme: Theme;
  dark: boolean;
  acrylic: boolean;
  /** AABBGGRR tint for the acrylic, as SetWindowCompositionAttribute wants it. */
  tint: number;
  vars: Record<string, string>;
}

export function computeLook(s: Settings, sys: SystemLook, styleName?: string | null, themeName?: string | null): Look {
  const theme = findTheme(themeName ?? s.Theme);
  const style = findStyle(styleName ?? s.Style);
  const dark = theme.dark ?? sys.dark;
  const acrylic = s.Acrylic && sys.transparency;
  const accent = hex(theme.accent ?? (dark ? sys.accentDark : sys.accentLight));
  const text = dark ? [255, 255, 255] : [0, 0, 0];
  const W = (a: number) => rgba(text, a); // a wash toward the text colour
  const A = (a: number) => rgba(accent, a);
  const T = 'transparent';

  // Shape: tile fill and outline, glyph tile, window edge.
  const [tileRest, tileHover, tileBorder, glyphBg, rootBorder] =
    style.name === 'Glass' ? [W(0x0c), W(0x22), W(0x26), W(0x1c), W(0x40)] // see-through panes with a bright hairline edge
    : style.name === 'Material' ? [A(0x14), A(0x36), T, A(0x3a), T] // tonal: tiles carry a little accent
    : style.name === 'Mono' ? [T, W(0x18), T, T, W(0x9a)] // flat; a dashed outline and a solid 1px frame
    : [T, W(dark ? 0x14 : 0x0f), T, A(dark ? 0x26 : 0x1f), T];

  // The glass: Windows' own grey for System/Light/Dark, the palette's colour otherwise; the style
  // decides how much of the desktop shows through.
  const tint = hex(theme.tint ?? (dark ? '#202020' : '#EEEEEE'));
  const baseAlpha = theme.tint ? theme.tintAlpha : dark ? 0xc0 : 0xc8;
  const alpha = Math.round(Math.min(0xf6, Math.max(0x40, baseAlpha * style.tintScale)));
  const solid = rgba(tint, 255);
  let fallback = T;
  if (!acrylic) fallback = solid;
  else if (style.name === 'Glass') fallback = 'linear-gradient(180deg, rgba(255,255,255,.133) 0%, rgba(255,255,255,0) 45%)';

  const vars: Record<string, string> = {
    '--text': dark ? '#fff' : rgba(text, 0xf0),
    '--text-2': dark ? W(0xc5) : W(0xc0),
    '--text-3': dark ? W(0x87) : W(0x8c),
    '--press': W(0x0a),
    '--field': dark ? rgba([255, 255, 255], 0x14) : rgba([255, 255, 255], 0xb3),
    '--stroke': dark ? rgba([255, 255, 255], 0x24) : rgba([0, 0, 0], 0x29),
    '--accent': rgba(accent, 255),
    '--tile-rest': tileRest,
    '--tile-hover': tileHover,
    '--tile-border': tileBorder,
    '--tile-border-w': style.name === 'Glass' ? '1px' : '0px',
    '--glyph-bg': glyphBg,
    '--root-border': rootBorder,
    '--root-border-w': style.name === 'Glass' || style.name === 'Mono' ? '1px' : '0px',
    '--tile-radius': `${style.tileRadius}px`,
    '--glyph-radius': `${style.glyphRadius}px`,
    '--font': style.font,
    '--fallback': fallback,
    '--dot-ring': solid,
    '--solid': solid,
    '--menu-bg': dark ? '#2c2c2c' : '#f9f9f9',
  };
  return {
    style, theme, dark, acrylic,
    tint: ((alpha << 24) | (tint[2] << 16) | (tint[1] << 8) | tint[0]) >>> 0,
    vars,
  };
}

const MEDIA: Record<string, string> = {
  VolumeUp: '', VolumeDown: '', Mute: '', Next: '', Previous: '', Stop: '',
};
const ZOOM: Record<string, string> = { Mute: '', Video: '', Share: '', Leave: '' };

/** Segoe Fluent Icons glyph for an item without an icon. */
export function glyph(it: Item): string {
  switch (it.Kind) {
    case 'Url': return '';
    case 'Hotkey': case 'HotkeySwitch': return '';
    case 'Text': return '';
    case 'Macro': case 'MacroToggle': return '';
    case 'Media': return MEDIA[it.Target] ?? '';
    case 'HomeAssistant': return '';
    case 'Zoom': return ZOOM[it.Target] ?? '';
    default: return '';
  }
}

export function tooltip(it: Item, ha?: string): string {
  const p = it.Placement ? `\nOpens at ${it.Placement.Width}×${it.Placement.Height} at ${it.Placement.X},${it.Placement.Y}` : '';
  switch (it.Kind) {
    case 'App': return `${it.Name}\n${it.Target}${it.Arguments ? ' ' + it.Arguments : ''}${p}`;
    case 'Url': return `${it.Name}\n${it.Target}`;
    case 'HomeAssistant': return `${it.Name}\n${it.Target}: ${ha ?? 'checking…'}\n${ha === 'on' ? 'Click to turn off (asks first)' : 'Click to turn on'}`;
    case 'Text': case 'Macro': case 'MacroToggle': return `${it.Name}\n${it.Target.length > 120 ? it.Target.slice(0, 120) + '…' : it.Target}`;
    default: return `${it.Name}\n${it.Kind}: ${it.Target}`;
  }
}

export const KINDS: { kind: string; label: string }[] = [
  { kind: 'App', label: 'Program, file or folder' },
  { kind: 'Url', label: 'Web address' },
  { kind: 'Hotkey', label: 'Keyboard shortcut' },
  { kind: 'HotkeySwitch', label: 'Shortcut switch (two shortcuts in turn)' },
  { kind: 'Text', label: 'Type text' },
  { kind: 'Macro', label: 'Macro (Super Macro syntax)' },
  { kind: 'MacroToggle', label: 'Macro toggle (two macros in turn)' },
  { kind: 'Media', label: 'Media key' },
  { kind: 'Zoom', label: 'Zoom meeting control' },
  { kind: 'HomeAssistant', label: 'Home Assistant switch' },
];
