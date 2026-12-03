import { Injectable } from '@angular/core';
import { HttpClient } from '@angular/common/http';

export interface Order { id: number; code: string; total: number; createdAt: string; }

@Injectable({ providedIn: 'root' })
export class OrdersApi {
  constructor(private http: HttpClient) {}

  getOrders(distributorId: number) {
    return this.http.get<{ count: number; total: number; orders: Order[] }>(`/api/orders/${distributorId}`);
  }
}
