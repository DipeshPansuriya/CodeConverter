import { Injectable } from '@angular/core';
import { BehaviorSubject } from 'rxjs';

@Injectable({ providedIn: 'root' })
export class GateService {
  readonly signedIn = new BehaviorSubject(false);
}
