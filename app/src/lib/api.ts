// Calls into the Rust side, typed.
import { invoke } from '@tauri-apps/api/core';
import type { Boot, Config, Item, Monitor, SystemLook } from './types';

export const api = {
  boot: () => invoke<Boot>('boot_info'),
  config: () => invoke<Config>('get_config'),
  save: (config: Config) => invoke('save_config', { config }),
  look: () => invoke<SystemLook>('look'),
  backdrop: (dark: boolean, tint: number, acrylic: boolean, round: boolean) => invoke('set_backdrop', { dark, tint, acrylic, round }),
  icon: (custom: string | undefined, kind: string, target: string, size = 64) =>
    invoke<string | null>('icon', { custom: custom ?? null, kind, target, size }),
  run: (id: string, admin = false) => invoke('run_item', { id, admin }),
  haRefresh: () => invoke<Record<string, string>>('ha_refresh'),
  haCached: () => invoke<Record<string, string>>('ha_cached'),
  haProtect: (token: string) => invoke<string>('ha_protect', { token }),
  haTest: () => invoke<string>('ha_test'),
  settings: (section?: string) => invoke('settings', { section: section ?? null }),
  monitors: () => invoke<Monitor[]>('monitors'),
  itemsFromPaths: (paths: string[]) => invoke<Item[]>('items_from_paths', { paths }),
  newId: () => invoke<string>('new_id'),
  openPath: (target: string) => invoke('open_path', { target }),
  startupEnabled: () => invoke<boolean>('startup_enabled'),
  haTestWith: (url: string, token: string) => invoke<string>('ha_test_with', { url, token }),
  haCredentialPath: () => invoke<string>('ha_credential_path'),
  dataFolder: () => invoke<string>('data_folder'),
  streamdeckScan: () => invoke<Candidate[]>('streamdeck_scan'),
  updateCheck: () => invoke<DesktopUpdate | null>('update_check'),
  updateInstall: () => invoke('update_install'),
};

export interface DesktopUpdate { version: string; current: string; notes?: string | null }

export interface Candidate {
  group: string;
  title: string;
  uuid: string;
  image_path?: string | null;
  item?: Item | null;
  reason?: string | null;
  already_imported: boolean;
  can_import: boolean;
  selected: boolean;
  detail?: string | null;
}

export const snapshot = <T>(v: T): T => JSON.parse(JSON.stringify(v));
