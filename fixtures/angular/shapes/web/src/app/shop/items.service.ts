import { inject, Injectable } from '@angular/core';
import { HttpClient } from '@angular/common/http';

@Injectable({ providedIn: 'root' })
export class ItemsService {
  private readonly http = inject(HttpClient);
  private readonly root = '/items';

  list() {
    return this.http.get(this.root);
  }

  one(id: string) {
    return this.http.get(`${this.root}/${id}`);
  }

  anywhere(address: string) {
    return this.http.get(address);
  }
}
