import { installTauriBridgeIfNeeded } from './tauriBridge';

// Must run before app.ts evaluates top-level `window.api.platform` access.
installTauriBridgeIfNeeded();

require('./app');
