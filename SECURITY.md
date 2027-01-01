# Security policy

## Reporting a vulnerability
Please report privately: open the **Security** tab of this repository and choose **Report a
vulnerability** (GitHub private vulnerability reporting). Do not open a public issue for a
security problem.

Include what you did, what happened, what you expected, and the commit you used. This is a
single-maintainer project: reports are handled on a best-effort basis.

## Supported versions
Only the latest commit on `main`.

## What the project does today
- The source folder is never changed; output goes to a separate folder.
- A local model is used only on a loopback address.

The tool reads and can build code from the project you point it at. Do not run it on a project you
do not trust. Converted output is not proven to behave like the original: review it, and check the
open routes listed in the report before you expose it.

The option that runs your old application and any gate marked as not yet reviewed are not safe for
untrusted projects.
