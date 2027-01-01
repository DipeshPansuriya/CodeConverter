import { AfterViewInit, Component, inject, OnInit, signal } from '@angular/core';
import { NgIf, NgTemplateOutlet } from '@angular/common';
import { RouterLink, RouterOutlet } from '@angular/router';
import { ChildComponent } from './child.component';
import { IfSignedInDirective } from './if-signed-in.directive';
import { GateService } from './gate.service';
import { ATTACKS } from './attacks';

@Component({
  selector: 'app-root',
  templateUrl: './app.component.html',
  imports: [ChildComponent, IfSignedInDirective, NgIf, NgTemplateOutlet, RouterLink, RouterOutlet],
})
export class AppComponent implements OnInit, AfterViewInit {
  private readonly gate = inject(GateService);
  readonly attacks = ATTACKS;
  readonly shown = signal(true);
  readonly name = signal('one');
  number = 1798612923234;
  readonly member = signal(true);
  readonly secret = '<p>PRIVATE</p>';
  readonly script = 'javascript:window.pwned=99';

  constructor() { console.log('parent constructor'); }
  ngOnInit() { console.log('parent ngOnInit'); }
  ngAfterViewInit() { console.log('parent ngAfterViewInit'); }

  toggle() { this.gate.signedIn.next(!this.gate.signedIn.value); }
}
