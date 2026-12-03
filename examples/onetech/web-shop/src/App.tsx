import { useEffect, useState } from 'react';

type Product = { id: number; name: string; price: number };

export function formatPrice(value: number) {
  return value.toLocaleString('vi-VN') + ' ₫';
}

export default function App() {
  const [products, setProducts] = useState<Product[]>([]);

  useEffect(() => {
    fetch('/api/products').then(r => r.json()).then(setProducts);
  }, []);

  return (
    <ul>
      {products.map(p => <li key={p.id}>{p.name}: {formatPrice(p.price)}</li>)}
    </ul>
  );
}
