import { Directive, input } from '@angular/core';

@Directive({ selector: '[shopMark]' })
export class MarkDirective {
  readonly shopMark = input<boolean>();
}
