// SPDX-License-Identifier: GPL-3.0-or-later
// Development only: Ctrl+Shift+D shows every state without a real connection.
import { useEffect, useState } from 'react';
import { FAKE_STATES, showFake } from '../lib/fake';

export default function FakeSwitcher() {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === 'd') {
        e.preventDefault();
        setOpen((o) => !o);
      }
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, []);
  if (!open) return null;
  return (
    <select className="field fixed top-2 left-1/4 z-30 w-1/2!" aria-label="Fake state" onChange={(e) => showFake(e.target.value)}>
      {FAKE_STATES.map((s) => <option key={s}>{s}</option>)}
    </select>
  );
}
