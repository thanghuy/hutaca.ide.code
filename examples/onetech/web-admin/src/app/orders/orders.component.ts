import { Component, OnInit } from '@angular/core';
import { OrdersApi, Order } from './orders.api';

@Component({
  selector: 'app-orders',
  templateUrl: './orders.component.html',
})
export class OrdersComponent implements OnInit {
  orders: Order[] = [];
  total = 0;

  constructor(private api: OrdersApi) {}

  ngOnInit(): void {
    this.load();
  }

  load() {
    this.api.getOrders(1).subscribe(res => {
      this.orders = res.orders;
      this.total = res.total;
    });
  }

  refresh = () => {
    this.load();
  };
}
