export type Line = { price: number; quantity: number };

export function total(lines: Line[]) {
  return lines.reduce((sum, l) => sum + l.price * l.quantity, 0);
}

export function discount(amount: number, percent: number) {
  return Math.round(amount * (100 - percent)) / 100;
}
