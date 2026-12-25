// SPDX-License-Identifier: GPL-3.0-or-later
// Opens the interface in a browser with a fake backend. Ctrl+Shift+D switches states.
process.env.TUNVIA_FAKE = '1';
const { createServer } = await import('vite');
const server = await createServer();
await server.listen();
server.printUrls();
