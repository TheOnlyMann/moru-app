import { expect, test } from 'bun:test';
import { worldChanges, worldReviewRows, type WorldScan } from './worldCopy';

const world: WorldScan = {
  world: 'Map', digest: 'scan', regions: 0, chunks: 0, unsupported: [], empty_entities: [],
  fields: Array.from({ length: 22 }, (_, i) => ({ id: `key.${i}`, kind: 'language', part: null, source: `Line ${i}` })),
  pack: {
    options: { source: 'en_us', target: 'ko_kr', force: true }, existing: false, input: null,
    destination: 'resources.zip', fallback: true, contexts: {}, references: {}, missing: [], extracted: 22,
  },
};

test('Force Extraction includes model suggestions across pages and respects deselection', () => {
  const changes = [{ id: 'key.0', text: '시작' }, { id: 'key.21', text: '끝' }];
  const proposal = { changes, provider_error: null };
  const rows = worldReviewRows(world, proposal);
  expect(worldChanges(world, proposal, rows)).toEqual(changes);
  rows[0]!.checked = false;
  rows[21]!.value = '도착';
  expect(worldChanges(world, proposal, rows)).toEqual([{ id: 'key.21', text: '도착' }]);
  rows[21]!.checked = false;
  expect(worldChanges(world, proposal, rows)).toBeNull();
});

test('only manual extraction can export without translations', () => {
  const failed = { changes: [], provider_error: 'Incomplete' };
  expect(worldChanges(world, failed, worldReviewRows(world, failed))).toBeNull();
  expect(worldChanges(world, null, worldReviewRows(world, null))).toEqual([]);
  const direct = { ...world, pack: null };
  const proposal = { changes: [{ id: 'key.0', text: '시작' }], provider_error: null };
  expect(worldChanges(direct, proposal, worldReviewRows(direct, proposal))).toBeNull();
});
