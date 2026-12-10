#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as esbuild from 'esbuild';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const srcRenderer = path.join(rootDir, 'src', 'renderer');
const outWeb = path.join(rootDir, 'dist', 'web');

fs.rmSync(outWeb, { recursive: true, force: true });
fs.mkdirSync(outWeb, { recursive: true });

// 1. Bundle renderer entry (with Tauri bridge + app.ts) into dist/web/app.bundle.js
await esbuild.build({
  entryPoints: [path.join(srcRenderer, 'tauriEntry.ts')],
  bundle: true,
  outfile: path.join(outWeb, 'app.bundle.js'),
  platform: 'browser',
  format: 'iife',
  target: ['chrome110', 'safari16', 'firefox115'],
  logLevel: 'info',
});

// 2. Copy static renderer assets (styles, fonts, icons)
fs.copyFileSync(path.join(srcRenderer, 'styles.css'), path.join(outWeb, 'styles.css'));
fs.cpSync(path.join(srcRenderer, 'fonts'), path.join(outWeb, 'fonts'), { recursive: true });
fs.cpSync(path.join(srcRenderer, 'icons'), path.join(outWeb, 'icons'), { recursive: true });

// 3. Copy index.html into dist/web
fs.copyFileSync(path.join(srcRenderer, 'index.html'), path.join(outWeb, 'index.html'));

console.log(`Built Tauri web assets -> ${path.relative(rootDir, outWeb)}`);
