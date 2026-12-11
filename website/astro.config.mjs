import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import react from '@astrojs/react';
import tailwindcss from '@tailwindcss/vite';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const cnamePath = path.join(__dirname, 'public', 'CNAME');
const cname = fs.existsSync(cnamePath)
  ? fs.readFileSync(cnamePath, 'utf8').trim()
  : '';

const envSiteUrl = (process.env.SITE_URL || '').trim().replace(/\/$/, '');
const repoName = (process.env.GITHUB_REPOSITORY || 'H4D3ZS/scion')
  .split('/')
  .pop()
  ?.trim() || 'scion';

// Auto-switch: custom domain (`SITE_URL` or `public/CNAME`) serves from root `/`;
// otherwise default to GitHub Pages project subpath `https://h4d3zs.github.io/<repo>`.
const hasCustomDomain = Boolean(envSiteUrl || cname);
const site = envSiteUrl || (cname ? `https://${cname}` : 'https://h4d3zs.github.io');
const base =
  process.env.WEBSITE_BASE?.trim() ||
  (hasCustomDomain ? '/' : `/${repoName}`);

export default defineConfig({
  site,
  base,
  integrations: [
    starlight({
      title: 'Scion Framework',
      description:
        'Scion Framework — direct-runtime native mobile UI framework in 100% Safe Rust. Authentic UIKit and Android Views, taffy layout, Copy signals, zero Skia or JS bridge.',
      tagline: '100% Safe Rust -> Native UIKit & Android Views',
      favicon: '/favicon.svg',
      customCss: ['./src/styles/custom.css'],
      social: [
        { icon: 'github', label: 'GitHub', href: 'https://github.com/H4D3ZS/scion' },
      ],
      head: [
        {
          tag: 'meta',
          attrs: {
            name: 'theme-color',
            content: '#090b0f',
          },
        },
        {
          tag: 'meta',
          attrs: {
            property: 'og:site_name',
            content: 'Scion Framework',
          },
        },
      ],
      sidebar: [
        {
          label: 'Start Here',
          items: [
            { label: 'Quick Start', slug: 'guides/quick-start' },
            { label: 'Why Scion Framework', slug: 'migrate/overview' },
          ],
        },
        {
          label: 'Migration Guides',
          items: [
            { label: 'Decision Matrix', slug: 'migrate/overview' },
            { label: 'From React Native', slug: 'migrate/from-react-native' },
            { label: 'From Flutter', slug: 'migrate/from-flutter' },
            { label: 'From SwiftUI & Compose', slug: 'migrate/from-native' },
            { label: 'Brownfield Adoption', slug: 'migrate/brownfield' },
          ],
        },
        {
          label: 'Tooling & Deploy',
          items: [
            { label: 'Native SDK Reference (Wave 1)', slug: 'guides/sdk-reference' },
            { label: 'Pure-Rust iOS Deploy', slug: 'guides/ios-deploy' },
            { label: 'Phonycode & External vphone', slug: 'guides/phonycode-vphone' },
            { label: 'Verification & App Store 2.5.2', slug: 'guides/verification-252' },
            { label: 'AI Agents (SKILL.md + MCP)', slug: 'guides/ai-agents-mcp' },
          ],
        },
        {
          label: 'Showcase & Benchmarks',
          items: [
            { label: 'Live Wasm Showcase', link: '/showcase/' },
            { label: 'Hardware Benchmarks Lab', link: '/benchmarks/' },
            { label: 'Builder Portfolio', link: '/portfolio/' },
          ],
        },
      ],
    }),
    react(),
  ],
  vite: {
    plugins: [tailwindcss()],
  },
});
