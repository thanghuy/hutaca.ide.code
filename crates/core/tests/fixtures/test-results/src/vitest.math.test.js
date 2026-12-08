import { describe, expect, it, test } from 'vitest';
import { add } from './math.js';

describe('add', () => {
  it('adds two numbers', () => {
    expect(add(1, 2)).toBe(3);
  });

  it('fails on purpose', () => {
    expect(add(1, 2)).toBe(4);
  });

  it.each([
    [1, 1, 2],
    [2, 2, 5],
  ])('%i + %i = %i', (a, b, sum) => {
    expect(add(a, b)).toBe(sum);
  });

  describe('nested', () => {
    it.skip('is skipped', () => {});
    it.todo('is todo');
    test('throws', () => {
      throw new Error('boom');
    });
  });
});

test('top level passes', () => {
  expect(true).toBe(true);
});
