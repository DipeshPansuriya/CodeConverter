# Contributing

Issues and pull requests are welcome. For a larger change, open an issue first.

## You need
macOS, Rust stable (1.98 or newer, with `rustfmt` and `clippy`), the Apple Command Line Tools,
.NET SDK 10 and Node.js for the parts that build output projects.

## Build and check
```sh
cargo install cargo-deny --version 0.22.3 --locked --root ./.tools
(cd crates/conv-angular/helper && npm ci --ignore-scripts)
scripts/check.sh
```
Tests that need third-party sample projects under `fixtures/cache` skip when they are absent.

One test (`a_written_project_passes_the_licence_check` in `conv-backend`) runs the licence
gate on a generated project. It needs `.tools/bin/cargo-deny` from the first command above and
the network, as it downloads the newest crates that project asks for. CI runs it with the
backend tests.

## Pull requests
- Keep one change per pull request and describe how you checked it.
- Do not commit secrets, `.env` files, personal data or machine-specific paths.
- Report security problems as described in [SECURITY.md](SECURITY.md), not in a pull request.
- By contributing you agree that your work is released under the [MIT license](LICENSE).
- Follow the [code of conduct](CODE_OF_CONDUCT.md).
