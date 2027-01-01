// The guard comes from a package the converter does not know.
import { allow } from 'company-auth';

export const secured = { canActivate: [allow] };
