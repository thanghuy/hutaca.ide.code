import { TestBed } from '@angular/core/testing';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { provideHttpClient } from '@angular/common/http';
import { OrdersApi } from './orders.api';

describe('OrdersApi', () => {
  let api: OrdersApi;
  let http: HttpTestingController;

  beforeEach(() => {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting()] });
    api = TestBed.inject(OrdersApi);
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => http.verify());

  it('gets the orders of a distributor', () => {
    api.getOrders(7).subscribe(r => expect(r.count).toBe(0));
    http.expectOne('/api/orders/7').flush({ count: 0, total: 0, orders: [] });
  });

  xit('pages through long lists', () => {});
});
