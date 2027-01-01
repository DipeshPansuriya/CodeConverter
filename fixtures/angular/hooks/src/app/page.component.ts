import { Component, inject, OnInit } from '@angular/core';
import { ActivatedRoute, RouterLink } from '@angular/router';

@Component({
  selector: 'app-page',
  template: `<p id="data">{{ data }}</p><input id="note" />`,
})
export class PageComponent implements OnInit {
  private readonly route = inject(ActivatedRoute);
  data = '';

  ngOnInit() {
    this.data = 'data of ' + this.route.snapshot.url.map((part) => part.path).join('/');
  }
}
