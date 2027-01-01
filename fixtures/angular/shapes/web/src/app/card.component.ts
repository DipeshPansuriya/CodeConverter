import { Component } from '@angular/core';

@Component({
  selector: 'shop-card',
  template: '<header><ng-content select="[title]"></ng-content></header><ng-content />',
})
export class CardComponent {}
