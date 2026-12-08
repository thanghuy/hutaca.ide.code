import { describe, expect, it, test } from 'vitest';
import { discount, total } from './cart';

describe('cart', () => {
  it('is empty at first', () => {
    expect(total([])).toBe(0);
  });

  it('adds price times quantity', () => {
    expect(total([{ price: 10_000, quantity: 2 }, { price: 5_000, quantity: 1 }])).toBe(25_000);
  });

  describe('discount', () => {
    it.each([
      [100_000, 10, 90_000],
      [99_999, 0, 99_999],
    ])('%i less %i%% is %i', (amount, percent, expected) => {
      expect(discount(amount, percent)).toBe(expected);
    });

    it.skip('caps at 50%', () => {});
  });
});

test('a single line is its own total', () => {
  expect(total([{ price: 12_500, quantity: 1 }])).toBe(12_500);
});
