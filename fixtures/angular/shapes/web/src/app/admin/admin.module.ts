import { NgModule } from '@angular/core';
import { CommonModule } from '@angular/common';
import { RouterModule } from '@angular/router';
import { AdminComponent } from './admin.component';
import { RowComponent } from './row.component';

@NgModule({
  declarations: [AdminComponent, RowComponent],
  imports: [CommonModule, RouterModule.forChild([{ path: 'users', component: AdminComponent }])],
})
export class AdminModule {}
