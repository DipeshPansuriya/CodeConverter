import { HttpInterceptorFn } from '@angular/common/http';
import { environment } from '../environments/environment';

export const baseInterceptor: HttpInterceptorFn = (req, next) =>
  next(req.clone({ url: `${environment.api}${req.url}` }));
