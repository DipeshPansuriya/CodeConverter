import { DestroyRef, Directive, inject, Input, OnInit, TemplateRef, ViewContainerRef } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { GateService } from './gate.service';

@Directive({ selector: '[ifSignedIn]' })
export class IfSignedInDirective implements OnInit {
  private readonly gate = inject(GateService);
  private readonly destroyRef = inject(DestroyRef);
  private wanted = true;
  private other?: TemplateRef<unknown>;
  private signedIn = false;
  private ready = false;

  constructor(
    private readonly template: TemplateRef<unknown>,
    private readonly container: ViewContainerRef,
  ) {}

  @Input() set ifSignedIn(wanted: boolean) {
    this.wanted = wanted;
    this.draw();
  }

  @Input() set ifSignedInElse(other: TemplateRef<unknown>) {
    this.other = other;
    this.draw();
  }

  ngOnInit() {
    this.ready = true;
    this.gate.signedIn.pipe(takeUntilDestroyed(this.destroyRef)).subscribe((signedIn) => {
      this.signedIn = signedIn;
      this.draw();
    });
  }

  private draw() {
    if (!this.ready) return;
    this.container.clear();
    if (this.signedIn === this.wanted) this.container.createEmbeddedView(this.template);
    else if (this.other) this.container.createEmbeddedView(this.other);
  }
}
