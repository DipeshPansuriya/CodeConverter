import { inject, Injectable } from '@angular/core';
import { CanActivate, CanActivateFn } from '@angular/router';

@Injectable({ providedIn: 'root' })
export class Session {
  signedIn = false;
}

export const signedIn: CanActivateFn = () => inject(Session).signedIn;

@Injectable({ providedIn: 'root' })
export class AdminGuard implements CanActivate {
  constructor(private readonly session: Session) {}
  canActivate() {
    return this.session.signedIn;
  }
}
