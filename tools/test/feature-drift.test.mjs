import test from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { DEFAULT_DOCS, parseDocFeatures, parseIssueFeatures, diffFeatures, hasDrift } from '../feature-drift.mjs';

test('default docs folder is the one this repo uses (#37)', () => {
  assert.equal(DEFAULT_DOCS, 'docs/setup');
});

test('parseDocFeatures reads "### F<n> - Title" headings', () => {
  const md = [
    '# 02 - Features',
    '### Mac coach',
    '- bullet without an id',
    '### F6 - Destructive-collision guard',
    '### F19 - Mouse-to-menu hints',
  ].join('\n');
  assert.deepEqual(parseDocFeatures(md), [
    { id: 'F6', title: 'Destructive-collision guard' },
    { id: 'F19', title: 'Mouse-to-menu hints' },
  ]);
});

test('parseIssueFeatures reads "[F<n>] Title" titles and keeps state/labels', () => {
  const issues = [
    { number: 6, title: '[F6] Destructive-collision guard', state: 'CLOSED', labels: [{ name: 'feature' }] },
    { number: 17, title: '[F17] Windows recorder', state: 'OPEN', labels: ['feature', 'on-beta'] },
    { number: 26, title: '[F] Landing: two laptops', state: 'OPEN', labels: ['feature', 'released'] },
  ];
  assert.deepEqual(parseIssueFeatures(issues), [
    { id: 'F6', number: 6, state: 'CLOSED', labels: ['feature'] },
    { id: 'F17', number: 17, state: 'OPEN', labels: ['feature', 'on-beta'] },
  ]);
});

test('diffFeatures flags an open issue labelled on-beta/released, not a closed one', () => {
  const doc = [
    { id: 'F16', title: 'Export / import + file sync' },
    { id: 'F17', title: 'Windows recorder' },
  ];
  const issues = [
    { id: 'F17', number: 17, state: 'OPEN', labels: ['feature', 'on-beta'] },
    { id: 'F16', number: 16, state: 'CLOSED', labels: ['feature', 'on-beta'] },
  ];
  const d = diffFeatures(doc, issues);
  assert.deepEqual(d.withoutIssue, []);
  assert.deepEqual(d.withoutDoc, []);
  assert.deepEqual(d.statusMismatch, [{ id: 'F17', number: 17, state: 'OPEN', labels: ['feature', 'on-beta'] }]);
  assert.equal(hasDrift(d), true);
});

test('diffFeatures finds doc features with no issue and [F] issues with no doc entry', () => {
  const doc = [{ id: 'F1', title: 'Key-combo privacy filter' }];
  const issues = [{ id: 'F2', number: 2, state: 'CLOSED', labels: [] }];
  const d = diffFeatures(doc, issues);
  assert.deepEqual(d.withoutIssue, [{ id: 'F1', title: 'Key-combo privacy filter' }]);
  assert.deepEqual(d.withoutDoc, [{ id: 'F2', number: 2, state: 'CLOSED', labels: [] }]);
});

test('a full agreement has no drift', () => {
  const both = [{ id: 'F1', title: 'Key-combo privacy filter' }];
  const d = diffFeatures(both, [{ id: 'F1', number: 1, state: 'CLOSED', labels: ['feature', 'on-beta'] }]);
  assert.deepEqual(d, { withoutIssue: [], withoutDoc: [], statusMismatch: [] });
  assert.equal(hasDrift(d), false);
});

test('the real feature doc in docs/setup carries the F1-F20 ids (#37)', () => {
  const dir = join(import.meta.dirname, '..', '..', 'docs', 'setup');
  const ids = readdirSync(dir)
    .filter((f) => f.endsWith('.md'))
    .flatMap((f) => parseDocFeatures(readFileSync(join(dir, f), 'utf8')))
    .map((f) => f.id);
  assert.deepEqual(ids, Array.from({ length: 20 }, (_, i) => `F${i + 1}`));
});
