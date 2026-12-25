// SPDX-License-Identifier: GPL-3.0-or-later
import { backend } from './backend';
import { importNotice } from './format';
import { useStore } from './store';
import type { ImportResult } from './types';

const report = (r: ImportResult | null) => {
  if (r) useStore.getState().say(importNotice(r));
};
const failed = () => useStore.getState().say({ key: 'notice.failed' });

/** Returns true when the user has to approve an http:// subscription first. */
export async function pasteLink(allowHttp = false): Promise<boolean> {
  try {
    const r = await backend.pasteLink(allowHttp);
    if (r.insecureUrl) return true;
    report(r);
  } catch {
    failed();
  }
  return false;
}
export const importQr = () => backend.importQr().then(report, failed);
export const importFile = () => backend.importFile().then(report, failed);
/** Runs a command and shows a plain message if it fails. */
export const run = (work: Promise<unknown>) => void work.catch(failed);
