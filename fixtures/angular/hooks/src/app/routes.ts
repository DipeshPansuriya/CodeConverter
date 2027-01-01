import { Routes } from '@angular/router';
import { AdminComponent } from './admin.component';
import { BrokenComponent } from './broken.component';
import { lists } from './lists';
import { PageComponent } from './page.component';
import { secured } from './secured';

export const routes: Routes = [
  { path: 'admin', component: AdminComponent, ...secured },
  // Two routes of one component, and one route with a parameter.
  { path: 'mine', component: PageComponent },
  { path: 'theirs', component: PageComponent },
  { path: 'item/:id', component: PageComponent },
  // A guard list read by index.
  { path: 'indexed', component: AdminComponent, canActivate: [lists[0]] },
  // A template that fails while it is drawn.
  { path: 'broken', component: BrokenComponent },
];
