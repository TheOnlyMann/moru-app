import { expect, test } from 'bun:test';
import { bitmapWidths, unihex, fontIssues, fontLookup, gameSample, indexSurfaces, layout, type Run, type Surface, type WorldPreview } from './worldPreview';
import type { WorldReviewRow } from './worldCopy';

const run = (key: string, line = 0, font: string | null = null): Run => ({ key, line, font, text: '', bold: false });
const row = (id: string, value: string): WorldReviewRow => ({
  field: { id, source: 'A', kind: 'language', part: null }, checked: false, hasSuggestion: false, value,
});
const lookup = fontLookup();
test('merge sign fragments across rows, preserve empty lines, use only selected neighbors', () => {
  const a = row('a', '가나다라마바A'), b = row('b', '다라');
  const rows = new Map([['a', a], ['b', b]]);
  const face: Surface = { kind: 'hanging_sign', part: 2, runs: [run('a', 2), run('b', 2)] };
  const result = () => layout(face, rows, 'a', lookup);
  expect(result().lines.map((l) => l.width)).toEqual([0, 0, 60, 0]);
  expect(result().overflow).toBe(false);
  b.checked = true;
  expect(result().overflow).toBe(true);
  expect(layout({ ...face, kind: 'sign' }, rows, 'a', lookup).overflow).toBe(false);
  expect(layout(face, rows, 'a', lookup, true).widest).toBe(12);
});
test('book page wraps at 114px and marks the fifteenth line', () => {
  const draft = row('a', 'A'.repeat(19 * 14));
  const surface: Surface = { kind: 'book_page', part: 5, runs: [run('a')] };
  const page = () => layout(surface, new Map([['a', draft]]), 'a', lookup);
  expect(page().lines).toHaveLength(14);
  expect(page().overflow).toBe(false);
  draft.value += '가';
  expect(page().overflow).toBe(true);
  draft.value = '한\n'.repeat(14) + '끝';
  expect(page().lines).toHaveLength(15);
});
test('font issues follow the translated key, not unrelated neighbors or the default font', () => {
  const surfaces: Surface[] = [
    { kind: 'language', part: 1, runs: [run('x', 0, 'demo:menu')] },
    { kind: 'sign', part: 1, runs: [run('x'), run('y', 0, 'demo:cycle')] },
  ];
  const data: WorldPreview = { surfaces, assets: {}, truncated: false, fonts: {
    'demo:menu': [{ type: 'reference', id: 'demo:spaces' }],
    'demo:spaces': [{ type: 'space', advances: { '가': 5 } }],
    'demo:cycle': [{ type: 'reference', id: 'demo:cycle' }],
    'demo:ok': [{ type: 'reference', id: 'minecraft:default' }],
  } };
  const view = indexSurfaces(data);
  const font = fontLookup(data.fonts);
  expect(view.get('x')).toHaveLength(2);
  expect(fontIssues(row('x', 'A'), surfaces, font)).toEqual([]);
  expect(fontIssues(row('x', '가'), surfaces, font)).toEqual([]);
  expect(fontIssues(row('x', '가나'), surfaces, font)).toEqual(['demo:menu']);
  expect(font('demo:ok', '나').status).toBeUndefined();
  expect(font('demo:menu', '나').status).toBe('missing');
  expect(font('demo:cycle', '가').status).toBe('unknown');
  expect(font('demo:unknown', '가').status).toBe('unknown');
});
test('bitmap cell widths use the last opaque column, scaled height and glyph spacing', () => {
  const pixels = new Uint8ClampedArray(8 * 4 * 4);
  pixels[(8 * 3 + 2) * 4 + 3] = 255;
  expect(bitmapWidths(pixels, 8, 4, 2, 1, 8)).toEqual([7, 0]);
});

test('in-game samples keep the face, font and escaped draft across Java formats', () => {
  const draft = row('a', '한글 "B"');
  const rows = new Map([['a', draft]]);
  const surface: Surface = { kind: 'sign', part: 2, runs: [run('a', 1, 'demo:sign')] };
  const command = (version: number) => gameSample(surface, rows, 'a', version)!;
  expect(command(4325)).toContain('oak_sign[block_entity_data=');
  expect(command(4325)).toContain('back_text:{messages:["",{"text":"한글 \\"B\\"","font":"demo:sign"},"",""]');
  expect(command(4189)).toContain('back_text:{messages:["\\"\\""');
  surface.part = 1;
  expect(command(2586)).toContain('oak_sign{BlockEntityTag:');
  expect(command(2586)).toContain('Text2:');
  surface.kind = 'book_page';
  surface.runs = [run('a')];
  draft.value = '문장\n두 번째 줄';
  expect(command(4325)).toContain('written_book[written_book_content=');
  expect(command(4325)).toContain('pages:["문장\\n두 번째 줄"]');
  expect(command(2586)).toContain('written_book{title:');
  draft.value = '%1$s';
  expect(gameSample(surface, rows, 'a', 4325)).toBeNull();
});

test('Java unihex uses inclusive overrides, half-pixel bold and default filters', () => {
  const table = unihex('AC00:' + '0400'.repeat(16) + '\n0041:' + '7C'.repeat(16),
    [{from:'가', to:'힣', left:1, right:15}]);
  expect(table('가')?.width).toBe(8);
  expect(table('A')?.width).toBe(3);
  expect(table('나')).toBeUndefined();
  const provider = { type: 'unihex' };
  const definitions = {
    'minecraft:default': [
      { type: 'reference', id: 'absent', filter: { jp: true } },
      { type: 'reference', id: 'include/unifont', filter: { uniform: false } },
    ],
    'minecraft:include/unifont': [provider],
    'demo:panel': [{type: 'space', advances: { A: 7 }}],
  };
  const loaded = new Map([[provider, table]]);
  const original = fontLookup(definitions, loaded);
  const patched = fontLookup(definitions, loaded, ['demo:panel']);
  expect(original('demo:panel', '가').status).toBe('missing');
  expect(patched('demo:panel', '가').width).toBe(8);
  expect(patched('demo:panel', 'A').width).toBe(7);
  expect(patched(null, '나').status).toBe('missing');
  const rows = new Map([['x', row('x', '가'.repeat(11))]]);
  const face: Surface = {kind:'sign', part:1, runs:[run('x',0,'demo:panel')]};
  expect(layout(face,rows,'x',patched).widest).toBe(88);
  face.runs[0]!.bold = true;
  expect(layout(face,rows,'x',patched).overflow).toBe(true);
});
