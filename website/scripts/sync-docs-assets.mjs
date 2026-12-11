#!/usr/bin/env node
/**
 * Copies machine-readable documentation from the repo root into `website/public/`
 * and emits `.well-known/agent-skills/index.json` so coding agents can discover and
 * fetch `llms.txt` and `SKILL.md` directly from the live domain.
 */
import crypto from 'node:crypto';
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

const digests = {};
for (const { src, dst } of assets) {
  if (!fs.existsSync(src)) {
    console.error(`[sync-docs-assets] missing source file: ${src}`);
    process.exit(1);
  }
  const buf = fs.readFileSync(src);
  fs.writeFileSync(dst, buf);
  const sha256 = crypto.createHash('sha256').update(buf).digest('hex');
  digests[path.basename(dst)] = { bytes: buf.length, sha256 };
  console.log(
    `[sync-docs-assets] ${path.relative(repoRoot, src)} -> ${path.relative(repoRoot, dst)} (${buf.length} bytes)`
  );
}

// Emit `.well-known/agent-skills/index.json` for automated agent skill discovery.
const wellKnownDir = path.join(publicDir, '.well-known', 'agent-skills');
fs.mkdirSync(wellKnownDir, { recursive: true });

const base = (
  process.env.WEBSITE_BASE?.trim() ||
  (process.env.SITE_URL?.trim() || fs.existsSync(path.join(publicDir, 'CNAME'))
    ? '/'
    : `/${(process.env.GITHUB_REPOSITORY || 'H4D3ZS/scion').split('/').pop()?.trim() || 'scion'}`)
).replace(/\/$/, '');

const indexPayload = {
  $schema: 'https://agentskills.io/schemas/index-v0.2.0.json',
  name: 'Scion Framework',
  repository: 'https://github.com/H4D3ZS/scion',
  llms: {
    url: `${base}/llms.txt`,
    sha256: digests['llms.txt'].sha256,
    bytes: digests['llms.txt'].bytes,
  },
  skills: [
    {
      name: 'scion',
      type: 'skill-md',
      description:
        'Write and verify native iOS/Android screens and apps with Scion Framework (100% Safe Rust, authentic UIKit / Android views, taffy layout, Copy signals).',
      url: `${base}/SKILL.md`,
      digest: `sha256:${digests['SKILL.md'].sha256}`,
      bytes: digests['SKILL.md'].bytes,
      install: 'npx skills add H4D3ZS/scion',
    },
  ],
};

const indexPath = path.join(wellKnownDir, 'index.json');
fs.writeFileSync(indexPath, JSON.stringify(indexPayload, null, 2) + '\n');
console.log(
  `[sync-docs-assets] emitted ${path.relative(repoRoot, indexPath)} (base="${base || '/'}")`
);
