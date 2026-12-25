// SPDX-License-Identifier: GPL-3.0-or-later
import { createPortal } from 'react-dom';
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { useT } from '../lib/i18n';

const PATHS = {
  power: 'M12 3v9M6.3 7.3a8 8 0 1 0 11.4 0',
  back: 'M15 5l-7 7 7 7',
  next: 'M9 5l7 7-7 7',
  plus: 'M12 5v14M5 12h14',
  refresh: 'M20 11a8 8 0 1 0-2.3 6.3M20 5v6h-6',
  more: 'M5 12h.01M12 12h.01M19 12h.01',
  settings: 'M4 7h9M19 7h1M4 17h1M11 17h9M16 4.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zM8 14.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5z',
  down: 'M12 5v14M6 13l6 6 6-6',
  up: 'M12 19V5M6 11l6-6 6 6',
  route: 'M7 4v16M4 7l3-3 3 3M17 20V4M14 17l3 3 3-3',
  close: 'M6 6l12 12M18 6L6 18',
  check: 'M5 12.5l4.5 4.5L19 7.5',
  gauge: 'M5.5 18a8.5 8.5 0 1 1 13 0M12 14l4-5',
  globe: 'M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17zM3.5 12h17M12 3.5c5 5 5 12 0 17M12 3.5c-5 5-5 12 0 17',
};

export function Icon({ name, size = 20 }: { name: keyof typeof PATHS; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" aria-hidden="true"
      strokeWidth={name === 'more' || name === 'check' ? 3 : size > 30 ? 1.5 : 1.8} strokeLinecap="round" strokeLinejoin="round">
      <path d={PATHS[name]} />
    </svg>
  );
}

export function Header({ title, onBack, children }: { title: string; onBack: () => void; children?: ReactNode }) {
  const t = useT();
  return (
    <header className="flex shrink-0 items-center gap-2 border-b border-line px-2 py-2">
      <button className="icon-btn" onClick={onBack} aria-label={t('common.back')} autoFocus>
        <Icon name="back" />
      </button>
      <h1 className="min-w-0 flex-1 text-md font-semibold">{title}</h1>
      {children}
    </header>
  );
}

export type MenuItem = { label: string; run: () => void; danger?: boolean };

export function Menu({ label, icon, items, tabIndex }: {
  label: string; icon: keyof typeof PATHS; items: MenuItem[]; tabIndex?: number;
}) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const el = list.current!;
    // Fixed position, so a scrolling list never cuts the menu off.
    const b = button.current!.getBoundingClientRect();
    const below = b.bottom + 4 + el.offsetHeight <= window.innerHeight;
    el.style.top = `${Math.max(8, below ? b.bottom + 4 : b.top - 4 - el.offsetHeight)}px`;
    el.style.right = `${window.innerWidth - b.right}px`;
    el.querySelector('button')?.focus();
    const away = (e: Event) => {
      const at = e.target as Node;
      if (!box.current?.contains(at) && !el.contains(at)) setOpen(false);
    };
    document.addEventListener('pointerdown', away);
    document.addEventListener('wheel', away);
    return () => {
      document.removeEventListener('pointerdown', away);
      document.removeEventListener('wheel', away);
    };
  }, [open]);

  const onKey = (e: KeyboardEvent) => {
    if (!open) return;
    const all = [...list.current!.querySelectorAll('button')];
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown') all[(at + 1) % all.length]?.focus();
    else if (e.key === 'ArrowUp') all[(at - 1 + all.length) % all.length]?.focus();
    else if (e.key === 'Escape' || e.key === 'Tab') {
      setOpen(false);
      button.current?.focus();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <div ref={box} onKeyDown={onKey}>
      <button ref={button} className="icon-btn" aria-label={label} aria-haspopup="menu" aria-expanded={open}
        tabIndex={tabIndex} onClick={() => setOpen(!open)}>
        <Icon name={icon} />
      </button>
      {/* In the body, because a moved row would become the frame of a fixed element. */}
      {open && createPortal(
        <div ref={list} role="menu" aria-label={label}
          className="fixed z-10 max-w-[calc(100vw-16px)] min-w-48 rounded-md border border-line bg-surface p-1">
          {items.map((i) => (
            <button key={i.label} role="menuitem"
              className={`block min-h-10 w-full rounded-md px-3 py-2 text-left hover:bg-bg focus:bg-bg ${i.danger ? 'text-danger' : ''}`}
              onClick={() => {
                setOpen(false);
                button.current?.focus();
                i.run();
              }}>
              {i.label}
            </button>
          ))}
        </div>,
        document.body,
      )}
    </div>
  );
}

export function Switch({ label, help, on, onChange }: {
  label: string; help?: string; on: boolean; onChange: (on: boolean) => void;
}) {
  const id = useId();
  return (
    <div className="flex min-h-12 items-center gap-4 py-1">
      <div className="min-w-0 flex-1">
        <div id={id}>{label}</div>
        {help && <div id={`${id}h`} className="text-sm text-muted">{help}</div>}
      </div>
      <button role="switch" aria-checked={on} aria-labelledby={id} aria-describedby={help ? `${id}h` : undefined}
        onClick={() => onChange(!on)} className="flex h-10 w-12 shrink-0 items-center justify-center rounded-md">
        <span className={`flex h-6 w-11 items-center rounded-full border px-1 ${on ? 'justify-end border-accent bg-accent' : 'justify-start border-muted'}`}>
          <span className={`h-3.5 w-3.5 rounded-full ${on ? 'bg-on-accent' : 'bg-muted'}`} />
        </span>
      </button>
    </div>
  );
}

export function Dialog({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => ref.current?.showModal(), []);
  return (
    <dialog ref={ref} aria-labelledby={id} onClose={onClose} onKeyDown={(e) => e.stopPropagation()}>
      <h2 id={id} className="mb-2 text-md font-semibold break-words">{title}</h2>
      {children}
    </dialog>
  );
}

export function Confirm({ title, text, yes, danger, onYes, onClose }: {
  title: string; text?: string; yes: string; danger?: boolean; onYes: () => void; onClose: () => void;
}) {
  const t = useT();
  return (
    <Dialog title={title} onClose={onClose}>
      {text && <p className="text-muted">{text}</p>}
      <div className="mt-4 flex flex-wrap justify-end gap-2">
        <button className="btn" onClick={onClose}>{t('common.cancel')}</button>
        <button className={`btn ${danger ? 'btn-danger' : 'btn-primary'}`} onClick={() => { onYes(); onClose(); }}>{yes}</button>
      </div>
    </Dialog>
  );
}
