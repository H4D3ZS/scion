import { useState } from 'react';

interface CommandItem {
  label: string;
  cmd: string;
  note: string;
}

const COMMANDS: CommandItem[] = [
  {
    label: 'Guardrails + 2.5.2 audit',
    cmd: 'scion check --strict',
    note: 'SCION001-020 static rules, docs sync, and release binary audit',
  },
  {
    label: '22-viewport layout audit',
    cmd: 'scion verify',
    note: '320pt-1024pt matrix, light/dark, 2.0x Dynamic Type, 44pt targets',
  },
  {
    label: 'Cross-platform iOS targets',
    cmd: 'scion devices --ios',
    note: 'Lists USB/Wi-Fi (usbmuxd), Simulators, and external vphone VMs',
  },
  {
    label: 'Install AI agent skill',
    cmd: 'npx skills add H4D3ZS/scion',
    note: 'Installs verified v0.1.0 SKILL.md recipes for Claude/Codex/Cursor',
  },
];

export default function CliQuickStrip() {
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);

  const copy = async (cmd: string, idx: number) => {
    try {
      await navigator.clipboard.writeText(cmd);
      setCopiedIdx(idx);
      setTimeout(() => setCopiedIdx(null), 1500);
    } catch {
      // Clipboard unavailable.
    }
  };

  return (
    <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
      {COMMANDS.map((item, idx) => (
        <div
          key={item.cmd}
          className="scion-card flex flex-col justify-between gap-2 p-4"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium" style={{ color: 'var(--scion-ink)' }}>
              {item.label}
            </span>
            <button
              type="button"
              onClick={() => copy(item.cmd, idx)}
              className="scion-mono cursor-pointer rounded px-2 py-0.5 text-[11px]"
              style={{
                border: '1px solid var(--scion-border)',
                background: 'var(--scion-surface-2)',
                color: copiedIdx === idx ? 'var(--scion-emerald)' : 'var(--scion-ink-muted)',
              }}
            >
              {copiedIdx === idx ? 'Copied' : 'Copy'}
            </button>
          </div>
          <code
            className="scion-mono block overflow-x-auto rounded px-3 py-2 text-xs"
            style={{
              background: '#0b0f16',
              color: '#f8fafc',
              border: '1px solid var(--scion-border)',
            }}
          >
            $ {item.cmd}
          </code>
          <p className="m-0 text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
            {item.note}
          </p>
        </div>
      ))}
    </div>
  );
}
