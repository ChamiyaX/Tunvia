// SPDX-License-Identifier: GPL-3.0-or-later
import { tauriBackend } from './tauri';
import type { Backend } from './types';

/** The fake is loaded only outside Tauri, when TUNVIA_FAKE=1 is set. */
export const canFake = __FAKE__ && !('__TAURI_INTERNALS__' in window);

export let backend: Backend = tauriBackend;

export async function chooseBackend() {
  if (__FAKE__ && canFake) backend = (await import('./fake')).fakeBackend;
}
