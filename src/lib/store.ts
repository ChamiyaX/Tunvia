// SPDX-License-Identifier: GPL-3.0-or-later
import { create } from 'zustand';
import type { AppEvent, LinkRequest, State, View } from './types';

export type Screen =
  | { name: 'home' | 'servers' | 'settings' | 'advanced' }
  | { name: 'host'; target: { server: string } | { group: string }; title: string }
  | { name: 'edit'; server: string };

type Notice = { key: string; values?: Record<string, number> };

export type Store = {
  view: View | null;
  state: State;
  /** When the connection came up, on this window's own clock. */
  since: number;
  traffic: { up: number; down: number; upTotal: number; downTotal: number } | null;
  active: { id: string; ms: number | null } | null;
  exit: { ip: string; country: string | null } | null;
  latency: Record<string, number | null>;
  link: LinkRequest | null;
  notice: Notice | null;
  screen: Screen;
  /** After the first change of screen, a new screen takes the keyboard focus. */
  moved: boolean;
  go: (screen: Screen) => void;
  say: (notice: Notice | null) => void;
  apply: (event: AppEvent) => void;
};

export const useStore = create<Store>((set) => ({
  view: null,
  state: { name: 'off' },
  since: 0,
  traffic: null,
  active: null,
  exit: null,
  latency: {},
  link: null,
  notice: null,
  screen: { name: 'home' },
  moved: false,
  go: (screen) => set({ screen, moved: true }),
  say: (notice) => set({ notice }),
  apply: (e) =>
    set((s) => {
      switch (e.type) {
        case 'view':
          return { view: e.view };
        case 'state':
          return e.state.name === 'on'
            ? { state: e.state, since: Date.now() - e.state.seconds * 1000 }
            : { state: e.state, traffic: null, active: null, exit: null };
        case 'traffic':
          return { traffic: { up: e.up, down: e.down, upTotal: e.up_total, downTotal: e.down_total } };
        case 'active':
          return { active: { id: e.id, ms: e.ms }, exit: s.active && s.active.id !== e.id ? null : s.exit };
        case 'exit':
          return { exit: { ip: e.ip, country: e.country } };
        case 'latency':
          return { latency: { ...s.latency, [e.id]: e.ms } };
        case 'link':
          return { link: e.request };
        case 'notice':
          return { notice: { key: `notice.${e.key}`, values: { count: e.count ?? 0, skipped: e.skipped ?? 0 } } };
      }
    }),
}));
