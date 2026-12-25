// SPDX-License-Identifier: GPL-3.0-or-later
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { chooseBackend } from './lib/backend';
import './styles/tokens.css';

// Set by the Rust side on Windows 11.
if ('__MICA__' in window) document.documentElement.dataset.mica = 'true';

void chooseBackend().then(() => {
  createRoot(document.getElementById('root')!).render(<StrictMode><App /></StrictMode>);
});
