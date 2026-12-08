import { invoke } from '@tauri-apps/api/core';

export const ssr = false;
export const prerender = false;

// Script errors go to error.log in the data folder: the windows have no visible console.
if (typeof window !== 'undefined' && !(window as any).__tlErrors) {
  (window as any).__tlErrors = true;
  const send = (m: string) => invoke('log_js', { message: m }).catch(() => {});
  window.addEventListener('error', (e) => send(`${e.message} at ${e.filename}:${e.lineno}:${e.colno}`));
  window.addEventListener('unhandledrejection', (e) => {
    const r = e.reason;
    send(`unhandled: ${r instanceof Error ? `${r.message}\n${r.stack ?? ''}` : String(r)}`);
  });
}
