import { Component, inject } from '@angular/core';
import { ItemsService } from './items.service';
import { MarkDirective } from './mark.directive';
import { MoneyPipe } from './money.pipe';

@Component({
  selector: 'shop-items',
  templateUrl: './items.component.html',
  imports: [MarkDirective, MoneyPipe],
})
export class ItemsComponent {
  private readonly items = inject(ItemsService);
}
