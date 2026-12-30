# Contributing

- One feature or fix per commit, with its tests and documentation in the same commit.
- Subject line: `type(scope): what changes`, with type `feat`, `fix`, `docs`, `test`, `refactor` or `chore`.
  Say why in the body when it is not obvious.
- Every commit must pass `scripts/check.sh`.
- A bug fix starts with a test that fails.
- Read the rules in [docs/architecture.md](docs/architecture.md) before touching merging, sync or the store.
- Record user-visible changes in [CHANGELOG.md](CHANGELOG.md).
- Contributions are accepted under the licence of the project, GPL-3.0-or-later.
- Use `Tokens::file_only` in anything that is not the real application.

`docs/features.md` lists what is planned. A commit that finishes a feature also updates its line there.
