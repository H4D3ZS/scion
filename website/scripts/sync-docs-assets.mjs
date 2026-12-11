#!/usr/bin/env node
/**
 * Copies machine-readable documentation from the repo root into `website/public/`
 * so coding agents can fetch `/llms.txt` and `/SKILL.md` directly from the live domain.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const websiteRoot = path.resolve(__dirname, '..');
const repoRoot = path.resolve(websiteRoot, '..');
const publicDir = path.join(websiteRoot, 'public');

fs.mkdirSync(publicDir, { recursive: true });

const assets = [
  { src: path.join(repoRoot, 'llms.txt'), dst: path.join(publicDir, 'llms.txt') },
  { src: path.join(repoRoot, 'skills', 'scion', 'SKILL.md'), dst: path.join(publicDir, 'SKILL.md') },
];

for (const { src, dst } of assets) {
  if (!fs.existsSync(src)) {
    console.error(`[sync-docs-assets] missing source file: ${src}`);
    process.exit(1);
  }
  fs.copyFileSync(src, dst);
  const bytes = fs.statSync(dst).size;
  console.log(`[sync-docs-assets] ${path.relative(repoRoot, src)} -> ${path.relative(repoRoot, dst)} (${bytes} bytes)`);
}
