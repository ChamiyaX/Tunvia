// SPDX-License-Identifier: GPL-3.0-or-later
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { AppEvent, Backend } from './types';

export const tauriBackend: Backend = {
  listen: (each) => listen<AppEvent>('app', (e) => each(e.payload)),
  load: () => invoke('load'),
  connect: () => invoke('connect'),
  disconnect: () => invoke('disconnect'),
  select: (id) => invoke('select', { id }),
  setSettings: (settings) => invoke('set_settings', { settings }),
  clipboardHasLink: () => invoke('clipboard_has_link'),
  pasteLink: (allowHttp) => invoke('paste_link', { allowHttp }),
  importQr: () => invoke('import_qr'),
  importFile: () => invoke('import_file'),
  updateSubscription: (id) => invoke('update_subscription', { id }),
  removeGroup: (id) => invoke('remove_group', { id }),
  removeServer: (id) => invoke('remove_server', { id }),
  testLatency: () => invoke('test_latency'),
  serverDetails: (id) => invoke('server_details', { id }),
  editView: (id) => invoke('edit_view', { id }),
  saveServer: (id, draft) => invoke('save_server', { id, draft }),
  undoEdit: (id) => invoke('undo_edit', { id }),
  saveGroup: (id, name, link, allowHttp) => invoke('save_group', { id, name, link, allowHttp }),
  groupHost: (id) => invoke('group_host', { id }),
  testHost: (id, value) => invoke('test_host', { id, value }),
  saveHost: (target, value) => invoke('save_host', { target, value }),
  saveProfile: (name, value) => invoke('save_profile', { name, value }),
  renameProfile: (id, name) => invoke('rename_profile', { id, name }),
  profileUsers: (id) => invoke('profile_users', { id }),
  deleteProfile: (id) => invoke('delete_profile', { id }),
  answerLink: (accept) => invoke('answer_link', { accept }),
  copyDiagnostics: () => invoke('copy_diagnostics'),
  repair: () => invoke('repair'),
  openPage: (page) => invoke('open_page', { page }),
  checkUpdates: () => invoke('check_updates'),
};
