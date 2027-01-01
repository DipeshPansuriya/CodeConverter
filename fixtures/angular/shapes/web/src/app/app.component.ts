import { Component } from '@angular/core';
import { RouterOutlet } from '@angular/router';
import { CardComponent } from './card.component';

@Component({
  selector: 'shop-root',
  imports: [RouterOutlet, CardComponent],
  template: '<shop-card><h1 title>Shop</h1><router-outlet /></shop-card>',
})
export class AppComponent {}
