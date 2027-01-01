import { Routes } from '@angular/router';
import { AdminGuard, signedIn } from './auth';

export const routes: Routes = [
  { path: '', redirectTo: 'items', pathMatch: 'full' },
  {
    path: 'items',
    canActivate: [signedIn],
    loadComponent: () => import('./shop/items.component').then(m => m.ItemsComponent),
  },
  {
    path: 'admin',
    canMatch: [AdminGuard],
    loadChildren: () => import('./admin/admin.module').then(m => m.AdminModule),
  },
];
