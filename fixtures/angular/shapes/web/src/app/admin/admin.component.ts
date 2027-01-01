import { Component } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { ItemsService } from '../shop/items.service';

@Component({
  selector: 'shop-admin',
  standalone: false,
  template: '<shop-row *ngIf="open" (picked)="pick($event)"></shop-row>',
})
export class AdminComponent {
  constructor(
    private readonly http: HttpClient,
    private readonly items: ItemsService,
  ) {}

  remove(id: string) {
    return this.http.delete('/items/' + id);
  }
}
