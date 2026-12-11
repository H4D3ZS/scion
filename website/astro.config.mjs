import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import react from '@astrojs/react';
import tailwindcss from '@tailwindcss/vite';

export default defineConfig({
  site: 'https://h4d3zs.github.io',
  base: process.env.WEBSITE_BASE || '/',
  integrations: [
    starlight({
      title: 'Scion Framework',
      description:
        'Scion Framework — direct-runtime native mobile UI framework in 100% Safe Rust. Authentic UIKit and Android Views, taffy layout, Copy signals, zero Skia or JS bridge.',
      tagline: '100% Safe Rust -> Native UIKit & Android Views',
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
            { label: 'Pure-Rust iOS Deploy', slug: 'guides/ios-deploy' },
            { label: 'Phonycode & External vphone', slug: 'guides/phonycode-vphone' },
            { label: 'Verification & App Store 2.5.2', slug: 'guides/verification-252' },
            { label: 'AI Agents (SKILL.md + MCP)', slug: 'guides/ai-agents-mcp' },
          ],
        },
        {
          label: 'Benchmarks',
          items: [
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
