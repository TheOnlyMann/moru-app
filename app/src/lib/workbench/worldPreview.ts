// Pack providers precede the local Java client. No network font loading.
import type { WorldKind, WorldReviewRow } from './worldCopy';

export type Run = { key: string | null; text: string; font: string | null; bold: boolean; line: number };
export type Surface = { dynamic?: boolean; kind: WorldKind; part: number; runs: Run[] };
type Provider = {
  hex_file?: string; sizes?: string; template?: string;
  size_overrides?: { from: string; to: string; left: number; right: number }[];
  type?: string; file?: string; id?: string; chars?: string[]; height?: number; ascent?: number;
  advances?: Record<string, number>; size?: number; shift?: number[]; skip?: string | string[]; filter?: unknown;
};
export type WorldPreview = {
  client?: { name: string; data_version: number } | null;
  editable_fonts?: string[];
  surfaces: Surface[];
  fonts: Record<string, Provider[]>;
  assets: Record<string, string>;
  truncated: boolean;
};
type Glyph = {
  width: number;
  boldOffset?: number;
  status?: 'missing' | 'unknown';
  draw?: (ctx: CanvasRenderingContext2D, x: number, y: number) => void;
};
type Lookup = (char: string) => Glyph | undefined;
export type FontLookup = (font: string | null, char: string) => Glyph;
const resource = (s: string) => s.includes(':') ? s : 'minecraft:' + s;
const builtin = 'minecraft:default';
const plain = (char: string): Glyph => ({
  width: char === ' ' ? 4 : "!.,:;|'i".includes(char) ? 2 : 'l'.includes(char) ? 3
    : 'I[]t'.includes(char) ? 4 : 'fk(){}<>'.includes(char) ? 5 : char.codePointAt(0)! < 128 ? 6 : /[가-힣]/u.test(char) ? 8 : 9,
});
const unknown = (char: string): Glyph => ({ ...plain(char), status: 'unknown' });

export function indexSurfaces(preview?: WorldPreview) {
  const result = new Map<string, Surface[]>();
  for (const surface of preview?.surfaces ?? []) {
    for (const key of new Set(surface.runs.map((r) => r.key))) {
      if (!key) continue;
      const list = result.get(key) ?? [];
      list.push(surface);
      result.set(key, list);
    }
  }
  return result;
}

// Java scales the last non-empty column of a bitmap cell, then adds one pixel.
export function bitmapWidths(pixels: Uint8ClampedArray, width: number, height: number, columns: number, rows: number, size: number) {
  const w = width / columns, h = height / rows;
  const advances: number[] = [];
  for (let j = 0; j < rows; j++) {
    for (let i = 0; i < columns; i++) {
      let edge = 0;
      for (let y = j * h; y < (j + 1) * h; y++) {
        for (let x = w - 1; x >= edge; x--) {
          if (pixels[(y * width + i * w + x) * 4 + 3]) { edge = x + 1; break; }
        }
      }
      advances.push(edge ? Math.round(edge * size / h) + 1 : 0);
    }
  }
  return advances;
}

// Unihex rows are 8, 16, 24 or 32 bits wide. Cache offsets only; decode
// the 16 scanlines for a character when it is actually used in a draft.
function hexIndex(text: string) {
  const offsets = new Map<number, number>();
  for (const m of text.matchAll(/^([0-9a-f]{4,6}):((?:[0-9a-f]{32}){1,4})\r?$/gim)) {
    offsets.set(parseInt(m[1]!, 16), m.index + m[1]!.length + 1);
  }
  return { text, offsets };
}

export function unihex(table: ReturnType<typeof hexIndex> | string, overrides: Provider['size_overrides'] = []): Lookup {
  const { text, offsets } = typeof table === 'string' ? hexIndex(table) : table;
  if (!offsets.size || !Array.isArray(overrides) || overrides.length > 256) return unknown;
  return (char) => {
    const code = char.codePointAt(0)!;
    const start = offsets.get(code);
    if (start === undefined) return;
    const end = text.indexOf('\n', start);
    const hex = text.slice(start, end < 0 ? undefined : end).trimEnd();
    const digits = hex.length / 16;
    const bits = digits * 4;
    const rows = Array.from({ length: 16 }, (_, i) => parseInt(hex.slice(i * digits, (i + 1) * digits), 16));
    const mask = rows.reduce((v, row) => v | row, 0);
    const range = overrides.find((o) => typeof o?.from === 'string' && typeof o.to === 'string'
      && code >= o.from.codePointAt(0)! && code <= o.to.codePointAt(0)!);
    const left = range?.left ?? (mask ? Math.clz32(mask) - (32 - bits) : 0);
    const right = range?.right ?? (mask ? bits - 32 + Math.clz32(mask & -mask) : bits - 1);
    if (!Number.isInteger(left) || !Number.isInteger(right) || left < 0 || right >= bits || left > right) return unknown(char);
    return { width: Math.floor((right - left + 1) / 2) + 1, boldOffset: 0.5, draw(ctx, x, y) {
      rows.forEach((row, j) => {
        for (let i = left; i <= right; i++) {
          if (row & (1 << (bits - 1 - i))) ctx.fillRect(x + (i - left) / 2, y + j / 2, 0.5, 0.5);
        }
      });
    } };
  };
}

async function texture(bytes: string) {
  const image = new Image();
  image.src = 'data:image/png;base64,' + bytes;
  await image.decode();
  const canvas = document.createElement('canvas');
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
  ctx.drawImage(image, 0, 0);
  // White glyph masks need ink on light paper. Retain colored icon pixels.
  const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height);
  const rgba = pixels.data;
  for (let i = 0; i < rgba.length; i += 4) {
    if (rgba[i] === 255 && rgba[i + 1] === 255 && rgba[i + 2] === 255) {
      rgba[i] = 37; rgba[i + 1] = 26; rgba[i + 2] = 18;
    }
  }
  ctx.putImageData(pixels, 0, 0);
  return canvas;
}

async function legacyPages(assets: WorldPreview['assets'], signal: AbortSignal): Promise<Lookup> {
  const sizes = atob(assets['minecraft:font/glyph_sizes.bin'] ?? '');
  if (sizes.length !== 65536) return unknown;
  const pages = new Map<number, HTMLCanvasElement>();
  await Promise.all(Object.entries(assets).map(async ([name, bytes]) => {
    if (signal.aborted) return;
    const id = /^minecraft:font\/unicode_page_([0-9a-f]{2})\.png$/.exec(name);
    if (id) pages.set(parseInt(id[1]!, 16), await texture(bytes));
  }));
  return (char) => {
    const code = char.codePointAt(0)!;
    const size = sizes.charCodeAt(code);
    if (!size) return;
    const image = pages.get(code >> 8);
    if (!image) return unknown(char);
    const left = size >> 4, width = (size & 15) + 1 - left;
    return { width: Math.floor(width / 2) + 1, boldOffset: 0.5,
      draw: (ctx, x, y) => ctx.drawImage(image, (code & 15) * 16 + left, code & 240, width, 16, x, y, width / 2, 8) };
  };
}

function bitmap(p: Provider, image: HTMLCanvasElement): Lookup {
  if (!Array.isArray(p.chars) || !p.chars.every((row) => typeof row === 'string')) return unknown;
  const rows = p.chars.map((row) => Array.from(row));
  const nx = rows[0]?.length, ny = rows.length, size = p.height ?? 8, ascent = p.ascent ?? 7;
  if (!nx || nx * ny > 65536 || rows.some((line) => line.length !== nx) || image.width % nx || image.height % ny ||
      !Number.isInteger(size) || size < 1 || size > 256 || !Number.isInteger(ascent) || Math.abs(ascent) > 256) return unknown;
  const w = image.width / nx, h = image.height / ny;
  const pixels = image.getContext('2d')!.getImageData(0, 0, image.width, image.height);
  const widths = bitmapWidths(pixels.data, image.width, image.height, nx, ny, size);
  const glyphs = new Map<string, Glyph>();
  rows.forEach((row, j) => row.forEach((c, i) => {
    const width = widths[j * nx + i];
    if (c === '\0' || !width) return;
    glyphs.set(c, { width, draw: (ctx, x, y) => ctx.drawImage(image, i * w, j * h, w, h, x, y + 7 - ascent, w * size / h, size) });
  }));
  return (char) => glyphs.get(char);
}

function trueType(p: Provider, face: FontFace): Lookup {
  const ctx = document.createElement('canvas').getContext('2d')!;
  const size = Number.isFinite(p.size) ? Math.max(1, Math.min(128, p.size!)) : 11;
  const [dx, dy] = Array.isArray(p.shift) && p.shift.every(Number.isFinite) ? p.shift : [];
  const skip = new Set(typeof p.skip === 'string' ? p.skip : Array.isArray(p.skip) ? p.skip.join('') : '');
  const font = size + 'px "' + face.family + '", monospace';
  return (char) => {
    if (skip.has(char)) return;
    // WebView may silently use a system fallback. Equal metrics are inconclusive.
    ctx.font = size + 'px monospace';
    const base = ctx.measureText(char);
    ctx.font = font;
    const actual = ctx.measureText(char);
    if (actual.width === base.width && actual.actualBoundingBoxRight === base.actualBoundingBoxRight &&
        actual.actualBoundingBoxAscent === base.actualBoundingBoxAscent) return unknown(char);
    return { width: actual.width, draw: (canvas, x, y) => {
      canvas.font = font;
      canvas.fillText(char, x + (dx ?? 0), y + 7 + (dy ?? 0));
    } };
  };
}

export function fontLookup(definitions: WorldPreview['fonts'] = {}, loaded = new Map<Provider, Lookup>(),
  fallbacks: string[] = [], fallback = builtin): FontLookup {
  const cache = new Map<string, Glyph>();
  let visits = 0;
  function resolve(id: string, char: string, seen: Set<string>): Glyph | undefined {
    if (++visits > 512 || seen.has(id) || seen.size > 24) return unknown(char);
    seen = new Set(seen).add(id);
    const providers = Object.hasOwn(definitions, id) ? definitions[id] : undefined;
    if (!providers) return [builtin, 'minecraft:uniform', 'minecraft:include/unifont'].includes(id) ? plain(char) : unknown(char);
    for (const p of providers) {
      if (!p || typeof p.type !== 'string') return unknown(char);
      if (p.filter) {
        if (typeof p.filter !== 'object' || Object.entries(p.filter).some(([key, value]) =>
          !['uniform', 'jp'].includes(key) || typeof value !== 'boolean')) return unknown(char);
        if (Object.values(p.filter).includes(true)) continue;
      }
      const type = p.type.replace(/^minecraft:/, '');
      if (type === 'space') {
        const width = p.advances?.[char];
        if (typeof width === 'number' && Number.isFinite(width)) return { width, draw: () => {} };
      } else if (type === 'reference' && typeof p.id === 'string') {
        const glyph = resolve(resource(p.id), char, seen);
        if (glyph) return glyph;
      } else {
        const match = loaded.get(p);
        if (!match) return unknown(char);
        const glyph = match(char);
        if (glyph) return glyph;
      }
    }
    if (fallbacks.includes(id)) return resolve(fallback, char, seen);
    return id === builtin && !definitions['minecraft:include/unifont'] &&
      !providers.some((p) => p?.type === 'legacy_unicode') ? plain(char) : undefined;
  }
  return (font, char) => {
    const id = font ? resource(font) : builtin;
    const key = id + '\0' + char;
    const old = cache.get(key);
    if (old) return old;
    visits = 0;
    const glyph = resolve(id, char, new Set()) ?? { width: 6, status: 'missing' as const };
    if (cache.size < 32768) cache.set(key, glyph);
    return glyph;
  };
}

export async function loadFonts(data: WorldPreview, signal: AbortSignal) {
  const loaded = new Map<Provider, Lookup>();
  const assets = new Map<string, HTMLCanvasElement | FontFace>();
  const tables = new Map<string, ReturnType<typeof hexIndex>>();
  let legacy: Lookup | undefined;
  for (const providers of Object.values(data.fonts)) {
    for (const p of providers) {
      if (signal.aborted) return;
      if (typeof p?.type !== 'string') continue;
      const type = p.type.replace(/^minecraft:/, '');
      try {
        if (type === 'legacy_unicode' && p.sizes === 'minecraft:font/glyph_sizes.bin'
          && p.template === 'minecraft:font/unicode_page_%s.png') {
          legacy ??= await legacyPages(data.assets, signal);
          loaded.set(p, legacy);
          continue;
        }
        const file = type === 'unihex' ? p.hex_file : p.file;
        if (typeof file !== 'string') continue;
        const id = resource(file), bytes = data.assets[id];
        if (!bytes) continue;
        if (type === 'unihex') {
          let table = tables.get(id);
          if (!table) {
            const buffer = Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0));
            const stream = new Blob([buffer]).stream().pipeThrough(new DecompressionStream('gzip'));
            table = hexIndex(await new Response(stream).text());
            tables.set(id, table);
          }
          loaded.set(p, unihex(table, p.size_overrides));
          continue;
        }
        if (type !== 'bitmap' && type !== 'ttf') continue;
        let asset = assets.get(id);
        if (!asset && type === 'bitmap') {
          asset = await texture(bytes);
        } else if (!asset) {
          const buffer = Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0));
          const face = await new FontFace('moru-' + crypto.randomUUID(), buffer).load();
          if (signal.aborted) return;
          document.fonts.add(face);
          signal.addEventListener('abort', () => document.fonts.delete(face), { once: true });
          asset = face;
        }
        assets.set(id, asset);
        loaded.set(p, asset instanceof FontFace ? trueType(p, asset) : bitmap(p, asset));
      } catch { /* Malformed optional fonts remain unverified. */ }
    }
  }
  return loaded;
}

export function fontIssues(row: WorldReviewRow, surfaces: Surface[], lookup: FontLookup) {
  const issues: string[] = [];
  if (!row.value.trim() || row.value === row.field.source) return issues;
  const fonts = new Set<string>();
  for (const surface of surfaces) {
    for (const run of surface.runs) if (run.key === row.field.id && run.font) fonts.add(run.font);
  }
  for (const font of fonts) {
    for (const char of row.value) {
      if (/\p{Script=Hangul}/u.test(char) && lookup(font, char).status) {
        issues.push(font);
        break;
      }
    }
  }
  return issues;
}

type Letter = { char: string; glyph: Glyph; width: number; bold: boolean; active: boolean };
type Line = { width: number; letters: Letter[] };

function visibleText(run: Run, row: WorldReviewRow | undefined, active: string, original: boolean) {
  if (!row) return run.key ? '…' : run.text;
  const draft = !original && row.value.trim() && (row.checked || run.key === active);
  const text = draft ? row.value : row.field.source;
  return row.field.id.includes('#') ? text : text.replace(/%%/g, '%');
}

export function layout(surface: Surface, rows: Map<string, WorldReviewRow>, active: string,
  lookup: FontLookup, original = false, defaultOnly = false) {
  const sign = surface.kind === 'sign' || surface.kind === 'hanging_sign';
  const book = surface.kind === 'book_page';
  const limit = sign ? (surface.kind === 'sign' ? 90 : 60) : book ? 114 : 200;
  const empty = (): Line => ({ width: 0, letters: [] });
  const lines = Array.from({ length: sign ? 4 : 1 }, empty);
  const missing = new Set<string>(), uncertain = new Set<string>();
  let dynamic = Boolean(surface.dynamic), count = 0, invalidBreak = false;
  for (const run of surface.runs) {
    const row = run.key ? rows.get(run.key) : undefined;
    const raw = visibleText(run, row, active, original);
    if ((!row && run.key) || /%(?:\d+\$)?s/.test(raw)) dynamic = true;
    let bold = run.bold;
    for (const char of raw.match(/§.|./gsu) ?? []) {
      if (++count > 4096) { dynamic = true; break; }
      if (char.startsWith('§') && char.length > 1) { bold = char.toLowerCase() === '§l'; continue; }
      if (char === '\r') continue;
      if (char === '\n') {
        if (sign) invalidBreak = true;
        else lines.push(empty());
        continue;
      }
      const glyph = lookup(defaultOnly ? null : run.font, char);
      if (glyph.status === 'missing') missing.add(char);
      if (glyph.status === 'unknown') uncertain.add(char);
      const width = glyph.width + (bold ? glyph.boldOffset ?? 1 : 0);
      let line = lines[sign ? run.line : lines.length - 1]!;
      if (!sign && line.letters.length && line.width + width > limit) {
        const split = line.letters.findLastIndex((letter) => letter.char === ' ');
        const next = empty();
        if (split >= 0 && char !== ' ') {
          next.letters = line.letters.splice(split + 1);
          line.letters.pop();
          line.width = line.letters.reduce((sum, g) => sum + g.width, 0);
          next.width = next.letters.reduce((sum, g) => sum + g.width, 0);
        }
        lines.push(next);
        line = next;
        if (char === ' ') continue;
      }
      line.letters.push({ char, glyph, bold, width, active: run.key === active });
      line.width += width;
    }
    if (count > 4096) break;
  }
  const widest = Math.ceil(Math.max(...lines.map((line) => line.width)));
  const overflow = invalidBreak || widest > limit || (book && lines.length > 14);
  return { lines, widest, limit, book, sign, overflow, dynamic, missing: [...missing], uncertain: [...uncertain] };
}

export function drawPreview(canvas: HTMLCanvasElement, view: ReturnType<typeof layout>) {
  const { book, sign, lines, limit } = view;
  const scale = 4, spacing = sign ? 10 : 9;
  const padding = 4;
  canvas.width = (limit + 2 * padding) * scale;
  canvas.height = (Math.max(book ? 14 : 1, Math.min(32, lines.length)) * spacing + 2 * padding) * scale;
  const ctx = canvas.getContext('2d')!;
  ctx.scale(scale, scale);
  ctx.translate(padding, padding);
  ctx.imageSmoothingEnabled = false;
  ctx.textBaseline = 'alphabetic';
  for (const [i, line] of lines.slice(0, 32).entries()) {
    const y = i * spacing;
    let x = sign ? Math.floor((limit - line.width) / 2) : 0;
    const over = line.width > limit || (book && i >= 14);
    if (over || line.letters.some((l) => l.active)) {
      ctx.fillStyle = over ? 'rgba(207,54,33,.28)' : 'rgba(222,170,47,.18)';
      ctx.fillRect(0, y - 1, limit, spacing);
    }
    for (const { char, glyph, width, bold } of line.letters) {
      ctx.fillStyle = glyph.status === 'missing' || over ? '#9d1b19' : '#251a12';
      for (let offset = 0; offset <= Number(bold); offset++) {
        if (glyph.draw) glyph.draw(ctx, x + offset * (glyph.boldOffset ?? 1), y);
        else {
          ctx.font = '9px "Malgun Gothic", sans-serif';
          ctx.fillText(glyph.status === 'missing' ? '□' : char, x + offset, y + 7, glyph.width);
        }
      }
      x += width;
    }
  }
  ctx.strokeStyle = view.overflow ? '#b22b21' : 'rgba(85,58,30,.36)';
  ctx.lineWidth = 0.5;
  ctx.setLineDash([1.5, 1]);
  ctx.strokeRect(0, -1, limit, spacing * (book ? 14 : sign ? 4 : Math.min(32, lines.length)));
}

// Reconstruct only visible literals. Never copy event payloads, selectors or
// executable data from the world into a command that the reviewer may run.
export function gameSample(surface: Surface, rows: Map<string, WorldReviewRow>, active: string, version: number) {
  const book = surface.kind === 'book_page';
  const hanging = surface.kind === 'hanging_sign';
  if (surface.dynamic || (!book && !hanging && surface.kind !== 'sign') || version < 2566 || (hanging && version < 3463)) return null;
  type Part = string | { text: string; font?: string; bold?: boolean };
  const lines: Part[][] = Array.from({ length: book ? 1 : 4 }, () => []);
  for (const run of surface.runs) {
    const row = run.key ? rows.get(run.key) : undefined;
    if (run.key && !row) return null;
    const text = visibleText(run, row, active, false);
    if (/%(?:\d+\$)?s/.test(text) || (!book && /[\r\n]/.test(text))) return null;
    if (run.font && !/^(?:[a-z0-9_.-]+:)?[a-z0-9_./-]+$/.test(run.font)) return null;
    if (!text) continue;
    const part: Part = run.font || run.bold ? { text, font: run.font ?? undefined, bold: run.bold || undefined } : text;
    lines[run.line]!.push(part);
  }
  const components = lines.map((parts) => {
    const value = parts.length > 1 ? { text: '', extra: parts } : parts[0] ?? '';
    const encoded = JSON.stringify(value);
    return version >= 4298 ? encoded : JSON.stringify(encoded);
  });
  const item = book ? 'written_book' : hanging ? 'oak_hanging_sign' : 'oak_sign';
  const id = hanging ? 'minecraft:hanging_sign' : 'minecraft:sign';
  let payload: string;
  if (book) {
    payload = '{title:"Moru",author:"Moru",pages:[' + components.join(',') + ']}';
  } else if (version >= 3463) {
    const side = surface.part === 2 ? 'back_text' : 'front_text';
    payload = '{id:"' + id + '",is_waxed:1b,' + side + ':{messages:[' + components.join(',') + ']}}';
  } else {
    payload = '{id:"' + id + '",' + components.map((text, i) => 'Text' + (i + 1) + ':' + text).join(',') + '}';
  }
  const data = version >= 3837
    ? '[' + (book ? 'written_book_content' : 'block_entity_data') + '=' + payload + ']'
    : book ? payload : '{BlockEntityTag:' + payload + '}';
  const command = '/give @s ' + item + data;
  return command.length <= 32000 ? command : null;
}
