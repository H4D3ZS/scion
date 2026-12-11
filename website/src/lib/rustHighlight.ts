/**
 * Lightweight, zero-dependency Rust syntax tokenizer for the side-by-side Source Drawer.
 * Produces safe typed tokens rendered as React <span> elements (no dangerouslySetInnerHTML).
 */

export type RustTokenKind =
  | 'plain'
  | 'comment'
  | 'string'
  | 'keyword'
  | 'type'
  | 'macro'
  | 'number'
  | 'attr';

export interface RustToken {
  kind: RustTokenKind;
  text: string;
}

const KEYWORDS = new Set([
  'pub',
  'fn',
  'let',
  'mut',
  'const',
  'struct',
  'enum',
  'impl',
  'for',
  'in',
  'if',
  'else',
  'match',
  'move',
  'use',
  'mod',
  'type',
  'return',
  'self',
  'Self',
  'true',
  'false',
  'as',
  'ref',
  'where',
  'static',
  'async',
  'await',
]);

const TOKEN_RE =
  /(\/\/[^\n]*|#!?\[[^\]]*\]|"(?:\\.|[^"\\])*"|\b(?:0x[0-9a-fA-F_]+|\d[\d_]*(?:\.\d+)?(?:f32|f64|u8|u16|u32|u64|usize|i32|i64)?)\b|\b[a-z_][a-zA-Z0-9_]*!|\b[A-Z][A-Za-z0-9_]*\b|\b[a-z_][a-zA-Z0-9_]*\b)/g;

export function tokenizeRustLine(line: string): RustToken[] {
  const tokens: RustToken[] = [];
  let lastIndex = 0;
  TOKEN_RE.lastIndex = 0;
  let match: RegExpExecArray | null;

  while ((match = TOKEN_RE.exec(line)) !== null) {
    if (match.index > lastIndex) {
      tokens.push({ kind: 'plain', text: line.slice(lastIndex, match.index) });
    }
    const text = match[0];
    let kind: RustTokenKind = 'plain';
    if (text.startsWith('//')) {
      kind = 'comment';
    } else if (text.startsWith('#')) {
      kind = 'attr';
    } else if (text.startsWith('"')) {
      kind = 'string';
    } else if (text.endsWith('!')) {
      kind = 'macro';
    } else if (/^\d/.test(text)) {
      kind = 'number';
    } else if (KEYWORDS.has(text)) {
      kind = 'keyword';
    } else if (/^[A-Z]/.test(text)) {
      kind = 'type';
    }
    tokens.push({ kind, text });
    lastIndex = match.index + text.length;
  }

  if (lastIndex < line.length) {
    tokens.push({ kind: 'plain', text: line.slice(lastIndex) });
  }
  return tokens;
}

export const RUST_TOKEN_COLORS: Record<RustTokenKind, string> = {
  plain: '#e6edf3',
  comment: '#768390',
  string: '#a5d6ff',
  keyword: '#ff7b72',
  type: '#ffa657',
  macro: '#d2a8ff',
  number: '#79c0ff',
  attr: '#f59e0b',
};
