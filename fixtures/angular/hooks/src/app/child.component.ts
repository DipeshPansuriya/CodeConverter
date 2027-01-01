import { AfterViewInit, Component, Input, OnChanges, OnDestroy, OnInit } from '@angular/core';

@Component({ selector: 'app-child', template: '<i>child {{ name }}</i>' })
export class ChildComponent implements OnChanges, OnInit, AfterViewInit, OnDestroy {
  @Input() name = '';
  constructor() { console.log('child constructor'); }
  ngOnChanges() { console.log('child ngOnChanges ' + this.name); }
  ngOnInit() { console.log('child ngOnInit'); }
  ngAfterViewInit() { console.log('child ngAfterViewInit'); }
  ngOnDestroy() { console.log('child ngOnDestroy'); }
}
