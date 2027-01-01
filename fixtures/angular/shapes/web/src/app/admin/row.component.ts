import { Component, EventEmitter, Output } from '@angular/core';

@Component({
  selector: 'shop-row',
  standalone: false,
  templateUrl: './row.component.html',
})
export class RowComponent {
  @Output() picked = new EventEmitter<string>();
}
