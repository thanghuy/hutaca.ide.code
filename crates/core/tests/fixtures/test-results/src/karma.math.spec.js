const add = (a, b) => a + b;

describe('add', () => {
  it('adds two numbers', () => {
    expect(add(1, 2)).toBe(3);
  });

  it('fails on purpose', () => {
    expect(add(1, 2)).toBe(4);
  });

  xit('is skipped', () => {});

  describe('nested', () => {
    it('throws', () => {
      throw new Error('boom');
    });
  });
});
