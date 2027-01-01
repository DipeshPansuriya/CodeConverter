import { Component } from '@angular/core';

@Component({ selector: 'app-broken', template: '<p id="half">BOOM-PRIVATE {{ missing.value.deep }}</p>' })
export class BrokenComponent {
  missing: any = null;
}
